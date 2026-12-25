// CrowdSec in its component's drawer: whether it protects, whom it blocks and why, and letting an
// address through.
import { useMutation, useQuery } from "@tanstack/react-query"
import { useState } from "react"
import CaretRightIcon from "~icons/ph/caret-right"
import { toast } from "sonner"

import { isUnread, type Schemas } from "@/api/client"
import { crowdSecQuery, queryClient } from "@/api/queries"
import { allowAddress } from "@/api/zeabur"
import { FilterField } from "@/components/filter-field"
import { FormField, TrimmedInput } from "@/components/form-field"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { Entry, FoldedRows, Sheet } from "@/components/section"
import { useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { reasonOf, type Standing, standingOf } from "@/model/crowdsec"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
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

const healthOf = { works: "ok", noVisits: "idle", notAsked: "idle", recording: "warn" } as const
const hasHealth = (standing: Standing): standing is keyof typeof healthOf => standing in healthOf

export function CrowdSec() {
  const t = useT()
  const read = useQuery(crowdSecQuery)
  const { data } = read
  if (isUnread(read))
    return (
      <section aria-labelledby="crowdsec-blocked" className="flex flex-col gap-2">
        <BlockedTitle />
        <Problem error={read.error} />
      </section>
    )
  if (!data) return <LoadingRows label={t("common.loading")} rows={2} />
  return (
    <>
      <StandingRow state={data} />
      {data.decisions ? (
        <>
          <Blocked {...data.decisions} />
          <Attacks attacks={data.decisions.attacks} />
        </>
      ) : null}
    </>
  )
}

function StandingRow({ state }: { state: Schemas.CrowdSec }) {
  const { t, locale } = useI18n()
  const standing = standingOf(state)
  const pulled = state.blocking.lastPull
  const why =
    standing === "works"
      ? t("crowdsec.works.why", new Intl.NumberFormat(locale).format(state.reading.lines))
      : standing === "notBlocking" && pulled
        ? t("crowdsec.notBlocking.since", formatAgo(pulled, locale))
        : standing === "unread"
          ? t("crowdsec.unread.why", state.reading.answered, state.reading.nodes)
          : t(`crowdsec.${standing}.why`)
  return (
    <Sheet>
      <Entry
        health={hasHealth(standing) ? healthOf[standing] : "fail"}
        title={t(`crowdsec.${standing}`)}
      >
        <p className="text-pretty text-secondary">{why}</p>
      </Entry>
    </Sheet>
  )
}

/** A scenario in words, with its own name beside it. */
function useReason() {
  const t = useT()
  return (scenario: string) => {
    const reason = reasonOf(scenario)
    const name = scenario.replace(/^crowdsecurity\//, "")
    return reason ? t("crowdsec.reasonNamed", t(`crowdsec.reason.${reason}`), name) : name
  }
}

function BlockedTitle() {
  const t = useT()
  return (
    <h3 id="crowdsec-blocked" className="type-body font-medium text-main">
      {t("crowdsec.blocked")}
    </h3>
  )
}

function Blocked({ blocked, more }: Schemas.Decisions) {
  const { t, locale } = useI18n()
  const reasonText = useReason()
  const [q, setQ] = useState("")
  const [allowing, setAllowing] = useState<string>()
  const needle = q.trim().toLowerCase()
  const shown = blocked.filter(({ address, scenarios }) =>
    [address, ...scenarios.map(reasonText)].join(" ").toLowerCase().includes(needle),
  )
  return (
    <section aria-labelledby="crowdsec-blocked" className="flex flex-col gap-2">
      <BlockedTitle />
      {blocked.length > FEW ? (
        <FilterField value={q} onChange={setQ} label={t("crowdsec.search")} wide />
      ) : null}
      {shown.length === 0 ? (
        <p className="type-body text-secondary">
          {t(blocked.length > 0 ? "crowdsec.noMatch" : "crowdsec.none")}
        </p>
      ) : (
        <Sheet>
          <FoldedRows items={shown} limit={FEW} keyOf={({ address }) => address}>
            {({ address, scenarios, until, country }) => (
              <div className="flex min-h-14 items-center gap-3 px-5 py-2.5 type-body">
                <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <span className="type-mono break-all text-main" translate="no">
                    {address}
                    {country ? ` (${country})` : null}
                  </span>
                  <span className="type-meta break-words text-secondary">
                    {t("common.list", scenarios.map(reasonText))}
                  </span>
                  <span className="type-meta text-secondary">
                    {t("crowdsec.until", formatAgo(until, locale))}
                  </span>
                </div>
                <Button
                  variant="outline"
                  size="sm"
                  aria-label={t("crowdsec.allowTitle", address)}
                  onClick={() => setAllowing(address)}
                >
                  {t("crowdsec.unblock")}
                </Button>
              </div>
            )}
          </FoldedRows>
        </Sheet>
      )}
      {more ? <p className="type-meta text-secondary">{t("crowdsec.more")}</p> : null}
      {allowing ? <Allow address={allowing} onClose={() => setAllowing(undefined)} /> : null}
    </section>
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
                size="sm"
                className="w-full"
                value={time}
                onValueChange={setTime}
                items={TIMES.map((value) => ({ value, label: t(`crowdsec.for.${value}`) }))}
              />
            </FormField>
            <FormField label={t("crowdsec.comment")} hint={t("crowdsec.commentHint")}>
              <TrimmedInput
                size="sm"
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
          <Button variant="ghost" size="sm" onClick={onClose}>
            {t("plan.cancel")}
          </Button>
          <Button size="sm" loading={allow.isPending} onClick={() => allow.mutate()}>
            {t("crowdsec.unblock")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function Attacks({ attacks }: { attacks: Schemas.SeenAttack[] }) {
  const { t, locale } = useI18n()
  const reasonText = useReason()
  if (attacks.length === 0) return null
  return (
    <Collapsible>
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {t("crowdsec.attacks")}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <ul className="flex flex-col gap-3 pt-3 type-body">
          {attacks.map(({ address, scenario, at }, index) => (
            // CrowdSec reports the same address and scenario more than once.
            // oxlint-disable-next-line react/no-array-index-key -- the list only changes whole
            <li key={index} className="flex flex-wrap items-baseline justify-between gap-x-4">
              <span className="type-mono break-all text-main" translate="no">
                {address}
              </span>
              {at ? (
                <time dateTime={at} className="type-meta text-secondary">
                  {formatAgo(at, locale)}
                </time>
              ) : null}
              <span className="w-full type-meta break-words text-secondary">
                {reasonText(scenario)}
              </span>
            </li>
          ))}
        </ul>
      </CollapsibleContent>
    </Collapsible>
  )
}
