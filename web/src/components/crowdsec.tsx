import { Card, CardBody } from "@zeabur-oss/design-system/components/card"
import { StatusDot } from "@/components/status"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Section } from "@zeabur-oss/design-system/components/section"
import { FoldedRows } from "@/components/folded"
import { Segmented } from "@/components/bits"
// CrowdSec on the cluster's Security page: whether it protects, whom it blocks and why, and letting
// an address through.
import { useMutation, useQuery } from "@tanstack/react-query"
import { useState } from "react"
import { toast } from "sonner"

import { isStatus, isUnread, type Schemas } from "@/api/client"
import { crowdSecQuery, queryClient } from "@/api/queries"
import { allowAddress } from "@/api/zeabur"
import { useOpenComponent } from "@/components/component-installs"
import { DocsLink } from "@/components/docs-link"
import { EmptyLine, NothingFound } from "@/components/empty-page"
import { FilterField } from "@/components/filter-field"
import { FormField, TrimmedInput } from "@/components/form-field"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"

import { useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { attackReason, type Standing, standingOf } from "@/model/crowdsec"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"
import { Select } from "@zeabur-oss/design-system/components/select"

const FEW = 5
const TIMES = ["always", "1", "30"] as const

const healthOf = { noVisits: "idle", notAsked: "idle", unread: "idle", recording: "warn" } as const
/** They pass without anyone doing something. */
const waiting = ["noVisits", "notAsked"]
const hasHealth = (standing: string): standing is keyof typeof healthOf => standing in healthOf

/** `installed` is undefined for a person who may not see what is installed. */
export function BlockAttacks({ installed }: { installed: boolean | undefined }) {
  const t = useT()
  const read = useQuery({ ...crowdSecQuery, enabled: installed !== false })
  if (installed === false || (read.error && isStatus(read.error, 404))) return null
  return (
    <Section id="crowdsec" title={t("crowdsec.title")}>
      <Card>
        {isUnread(read) ? (
          <CardBody>
            <Problem error={read.error} />
          </CardBody>
        ) : read.data ? (
          <State state={read.data} />
        ) : (
          <CardBody>
            <LoadingRows label={t("common.loading")} rows={2} />
          </CardBody>
        )}
      </Card>
    </Section>
  )
}

function State({ state }: { state: Schemas.CrowdSec }) {
  const { t, locale } = useI18n()
  const standing = standingOf(state)
  const { lines } = state.reading
  const canRead = state.reading.state !== "notUnderstood" && state.reading.state !== "stopped"
  return (
    <>
      {standing === "works" ? null : <StandingRow standing={standing} state={state} />}
      {state.decisions ? <Decisions {...state.decisions} canRead={canRead} /> : null}
      {canRead && lines > 0 ? (
        <CardBody>
          <p className="type-meta text-secondary">
            {t("crowdsec.visits", new Intl.NumberFormat(locale).format(lines))}
          </p>
        </CardBody>
      ) : null}
    </>
  )
}

/** What keeps it from protecting, or that it has nothing to do yet. */
function StandingRow({
  standing,
  state,
}: {
  standing: Exclude<Standing, "works">
  state: Schemas.CrowdSec
}) {
  const { t, locale } = useI18n()
  const open = useOpenComponent()
  const pulled = state.blocking.lastPull
  const health = hasHealth(standing) ? healthOf[standing] : "fail"
  const why =
    standing === "notBlocking" && pulled
      ? t("crowdsec.notBlocking.since", formatAgo(pulled, locale))
      : standing === "unread"
        ? t("crowdsec.unread.why", state.reading.answered, state.reading.nodes)
        : standing === "notUnderstood"
          ? t(
              "crowdsec.notUnderstood.why",
              new Intl.NumberFormat(locale).format(state.reading.lines),
            )
          : t(`crowdsec.${standing}.why`)
  return (
    <ListRow
      as="div"
      leading={<StatusDot health={health} />}
      title={t(`crowdsec.${standing}`)}
      actions={
        waiting.includes(standing) || standing === "notUnderstood" ? null : (
          <Button variant="secondary" onClick={() => open("crowdsec")}>
            {t("crowdsec.open")}
          </Button>
        )
      }
      description={
        <>
          <p className="text-pretty text-secondary">{why}</p>
          {standing === "notUnderstood" ? (
            <DocsLink page="cluster/components" anchor={t("crowdsec.notUnderstood.docsAnchor")}>
              {t("crowdsec.notUnderstood.docs")}
            </DocsLink>
          ) : null}
        </>
      }
    />
  )
}

function Decisions({ blocked, attacks, more, canRead }: Schemas.Decisions & { canRead: boolean }) {
  const t = useT()
  const [q, setQ] = useState("")
  const [latest, setLatest] = useState(false)
  return (
    <>
      <CardBody>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <Segmented
            label={t("crowdsec.title")}
            value={latest ? "latest" : "blocked"}
            onChange={(next) => setLatest(next === "latest")}
            options={[
              { value: "blocked", label: t("crowdsec.blocked", blocked.length) },
              { value: "latest", label: t("crowdsec.attacks") },
            ]}
          />
          {!latest && (q || blocked.length > FEW) ? (
            <FilterField value={q} onChange={setQ} label={t("crowdsec.search")} />
          ) : null}
        </div>
      </CardBody>
      {latest ? (
        <Attacks attacks={attacks} canRead={canRead} />
      ) : (
        <Blocked blocked={blocked} more={more} q={q} onSearch={setQ} />
      )}
    </>
  )
}

/** A scenario in words, with its own name beside it. */
function useReason() {
  const t = useT()
  return (scenario: string) => {
    const reason = attackReason(scenario)
    const name = scenario.replace(/^crowdsecurity\//, "")
    return reason ? t("crowdsec.reasonNamed", t(`crowdsec.reason.${reason}`), name) : name
  }
}

function useCountry() {
  const { locale } = useI18n()
  const names = new Intl.DisplayNames([locale], { type: "region", fallback: "code" })
  return (code: string) => names.of(code) ?? code
}

function Blocked({
  blocked,
  more,
  q,
  onSearch,
}: Omit<Schemas.Decisions, "attacks"> & { q: string; onSearch: (q: string) => void }) {
  const { t, locale } = useI18n()
  const reasonText = useReason()
  const country = useCountry()
  const [allowing, setAllowing] = useState<string>()
  const needle = q.trim().toLowerCase()
  const shown = blocked.filter(({ address, scenarios }) =>
    [address, ...scenarios.map(reasonText)].join(" ").toLowerCase().includes(needle),
  )
  return (
    <>
      {blocked.length === 0 ? (
        <EmptyLine>{t("crowdsec.none")}</EmptyLine>
      ) : shown.length === 0 ? (
        // As tall as its content: it would fill the sheet and push the last row out.
        <div>
          <NothingFound
            framed
            title={t("crowdsec.noMatch")}
            query={q}
            onClear={() => onSearch("")}
          />
        </div>
      ) : (
        <FoldedRows items={shown} limit={FEW} keyOf={({ address }) => address}>
          {({ address, scenarios, until, country: code }) => (
            <ListRow
              title={
                <span className="flex flex-wrap items-baseline gap-x-2">
                  <span className="type-mono break-all text-main" translate="no">
                    {address}
                  </span>
                  {code ? <span className="type-meta text-secondary">{country(code)}</span> : null}
                </span>
              }
              description={
                <div className="flex flex-col gap-0.5">
                  <span>{t("common.list", scenarios.map(reasonText))}</span>
                  <span className="type-meta text-secondary">
                    {t("crowdsec.until", formatAgo(until, locale))}
                  </span>
                </div>
              }
              actions={
                <Button
                  variant="secondary"
                  aria-label={t("crowdsec.allowTitle", address)}
                  onClick={() => setAllowing(address)}
                >
                  {t("crowdsec.unblock")}
                </Button>
              }
            />
          )}
        </FoldedRows>
      )}
      {more ? (
        <CardBody>
          <p className="type-meta text-secondary">{t("crowdsec.more")}</p>
        </CardBody>
      ) : null}
      {allowing ? <Allow address={allowing} onClose={() => setAllowing(undefined)} /> : null}
    </>
  )
}

/** Its decisions are gone once CrowdSec answers. */
const forget = (address: string) =>
  queryClient.setQueryData(crowdSecQuery.queryKey, (state) =>
    state?.decisions
      ? {
          ...state,
          decisions: {
            ...state.decisions,
            blocked: state.decisions.blocked.filter((b) => b.address !== address),
          },
        }
      : state,
  )

function Allow({ address, onClose }: { address: string; onClose: () => void }) {
  const t = useT()
  const [time, setTime] = useState<string>("always")
  const [comment, setComment] = useState("")
  const allow = useMutation({
    mutationFn: () =>
      allowAddress({ address, comment, ...(time === "always" ? {} : { days: Number(time) }) }),
    onSuccess: () => {
      forget(address)
      toast.success(t("crowdsec.allowed", address))
      onClose()
    },
  })
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent>
        <DialogHeader closeLabel={t("common.close")}>
          <DialogTitle>{t("crowdsec.allowTitle", address)}</DialogTitle>
          <DialogDescription>{t("crowdsec.allowWhy")}</DialogDescription>
        </DialogHeader>
        <DialogBody>
          <div className="flex flex-col gap-5">
            <FormField label={t("crowdsec.allowFor")}>
              <Select
                className="w-full"
                value={time}
                onValueChange={setTime}
                items={TIMES.map((value) => ({ value, label: t(`crowdsec.for.${value}`) }))}
              />
            </FormField>
            <FormField label={t("crowdsec.comment")} hint={t("crowdsec.commentHint")}>
              <TrimmedInput
                value={comment}
                maxLength={60}
                autoComplete="off"
                onValue={setComment}
              />
            </FormField>
            {allow.error ? <Problem error={allow.error} /> : null}
          </div>
        </DialogBody>
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            {t("plan.cancel")}
          </Button>
          <Button loading={allow.isPending} onClick={() => allow.mutate()}>
            {t("crowdsec.unblock")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function Attacks({ attacks, canRead }: { attacks: Schemas.SeenAttack[]; canRead: boolean }) {
  const { t, locale } = useI18n()
  const reasonText = useReason()
  if (attacks.length === 0) {
    const none = canRead ? "crowdsec.noAttacks" : "crowdsec.notReading"
    return <EmptyLine>{t(none)}</EmptyLine>
  }
  return (
    <ul className="divide-y divide-rule">
      {attacks.map(({ address, scenario, at }, index) => (
        // CrowdSec reports the same address and scenario more than once.
        // oxlint-disable-next-line react/no-array-index-key -- the list only changes whole
        <ListRow
          key={index}
          title={
            <span className="type-mono break-all text-main" translate="no">
              {address}
            </span>
          }
          description={reasonText(scenario)}
          meta={
            at ? (
              <time dateTime={at} className="shrink-0 type-meta text-secondary">
                {formatAgo(at, locale)}
              </time>
            ) : null
          }
        />
      ))}
    </ul>
  )
}
