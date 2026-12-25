// Connecting to a database or object store from the internet: open it, who may connect, close it.
import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"
import WarningFillIcon from "~icons/ph/warning-fill"

import { clusterQuery, projectQuery } from "@/api/queries"
import { CopyButton } from "@/components/bits"
import { FormField } from "@/components/form-field"
import { GateTip, useGate } from "@/components/gate"
import { FactValue, OverviewFact } from "@/components/overview-card"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { usePlanner, usePlanStep } from "@/components/plan/planner"
import { Mono } from "@/components/reveal"
import { useT } from "@/i18n"
import {
  closeChange,
  formOf,
  isIp,
  openChange,
  openedOf,
  outsideOf,
  problemsOf,
  rangesOf,
  type Address,
  type Inside,
  type Internet,
  type Opening,
} from "@/model/internet-access"
import type { ObjectAddress } from "@/api/queries"
import { Group, GroupRow } from "@/components/group"
import type { Endpoint } from "@/model/service"
import { Alert, AlertDescription, AlertTitle } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

/** The Service that opens `inside`, from the project as last read. */
function useOpened(project: string, inside: Inside): Endpoint | undefined {
  return openedOf(useQuery(projectQuery(project)).data?.endpoints ?? [], inside)
}

interface Store {
  project: string
  /** The operator's object. */
  root: ObjectAddress
  /** The name on screen. */
  title: string
  inside: Inside
  internet: Internet
  /** What protects the data. */
  secret: "password" | "accessKey"
}

interface Uri {
  label: string
  of: (address: Address, options?: string) => string
}

/** `uri` writes the line a client connects with, for an address outside. */
export function InternetAccess({ uri, ...store }: Store & { uri: Uri }) {
  const t = useT()
  const { internet } = store
  const opened = useOpened(store.project, store.inside)
  // Nothing to say of one that only another tool changes, or whose object did not read.
  const silent =
    internet.type === "refused" && (internet.reason === "unmanaged" || internet.reason === "unread")
  if (!opened && silent) return null
  return (
    <Group id="internet" title={t("internet.title")}>
      {opened ? (
        <Opened {...store} opened={opened} uri={uri} />
      ) : (
        <GroupRow title={t("internet.closed")} sub={<Closed {...store} />}>
          <Edit {...store} opened={undefined} />
        </GroupRow>
      )}
    </Group>
  )
}

function Opened({ opened, uri, ...store }: Store & { opened: Endpoint; uri: Uri }) {
  const t = useT()
  const { internet } = store
  const options = internet.type === "offered" ? (internet.options ?? undefined) : undefined
  return (
    <div className="divide-y divide-main">
      {internet.type === "refused" && internet.reason === "noPassword" ? (
        <Note tone="fail">{t(`internet.unprotected.${store.secret}`)}</Note>
      ) : null}
      <Addresses opened={opened} uri={uri} options={options} />
      <Allowed opened={opened}>
        <Edit {...store} opened={opened} />
      </Allowed>
      <Close {...store} />
    </div>
  )
}

/** The button that opens it, or changes how it is open. */
function Edit({ opened, ...store }: Store & { opened: Endpoint | undefined }) {
  const t = useT()
  const gate = useGate(store.project, "changeDomains")
  const [editing, setEditing] = useState(false)
  const { internet } = store
  if (internet.type !== "offered") return null
  return (
    <>
      <GateTip gate={gate}>
        <Button
          size="sm"
          variant={opened ? "secondary" : "default"}
          onClick={() => setEditing(true)}
        >
          {t(opened ? "internet.edit" : "internet.open")}
        </Button>
      </GateTip>
      {editing ? (
        <OpenForm {...store} opening={internet} opened={opened} onClose={() => setEditing(false)} />
      ) : null}
    </>
  )
}

function Close({ project, root, title, inside }: Store) {
  const t = useT()
  const gate = useGate(project, "changeDomains")
  const planner = usePlanner(project)
  const close = () =>
    planner.plan({
      title: t("internet.closeTitle", title),
      changes: [closeChange(root, inside)],
    })
  return (
    <>
      <GroupRow
        title={t("internet.close")}
        sub={
          <>
            {t("internet.closeNote")}
            <span className="block">{t("internet.keeps")}</span>
          </>
        }
      >
        <GateTip gate={gate}>
          <Button size="sm" variant="secondary-destructive" onClick={close}>
            {t("ports.closeShort")}
          </Button>
        </GateTip>
      </GroupRow>
      {planner.dialog}
    </>
  )
}

/** Who connects while it is closed, or why it cannot be opened. */
function Closed({ internet, secret }: Store) {
  const t = useT()
  if (internet.type === "offered") return t("internet.closedNote")
  if (internet.reason === "noPassword") return t(`internet.refused.${secret}`)
  return internet.reason === "severalMembers" ? t("internet.refused.severalMembers") : null
}

function Note({ tone, children }: { tone: "warn" | "fail"; children: ReactNode }) {
  return (
    <p className={`px-4 py-3 text-xs ${tone === "fail" ? "text-fail-strong" : "text-warn-strong"}`}>
      {children}
    </p>
  )
}

/** The connection string, the addresses and the port, or what a client waits for. */
function Addresses({ opened, uri, options }: { opened: Endpoint; uri: Uri; options?: string }) {
  const t = useT()
  const { addresses, port, waiting } = outsideOf(opened)
  const limited = !!opened.opens?.sources
  const first = addresses[0]
  return (
    <>
      {waiting ? (
        <Note tone="warn">
          <Waiting nodePort={waiting.nodePort} limited={limited} />
        </Note>
      ) : null}
      {first ? (
        <dl className="divide-y divide-main">
          <Copyable label={uri.label} values={[uri.of(first, options)]} />
          <Copyable
            label={isIp(first.host) ? "IP" : t("db.host")}
            values={addresses.map((a) => a.host)}
          />
          <Copyable label={t("db.port")} values={[String(port)]} />
        </dl>
      ) : null}
    </>
  )
}

function Copyable({ label, values }: { label: string; values: string[] }) {
  return (
    <div className="flex min-w-0 gap-4 px-4 py-2">
      <dt className="w-25 shrink-0 py-1 text-sm text-secondary">{label}</dt>
      <dd className="flex max-w-full min-w-0 flex-1 flex-col items-start">
        {values.map((value) => (
          <FactValue key={value}>
            <Mono text={value} />
            <CopyButton value={value} of={label} />
          </FactValue>
        ))}
      </dd>
    </div>
  )
}

function Waiting({ nodePort, limited }: { nodePort: number | undefined; limited: boolean }) {
  const t = useT()
  if (nodePort !== undefined) return t("internet.nodePort", nodePort)
  return t(limited ? "internet.waitingLimited" : "internet.waiting")
}

/** The addresses that may connect, and whether others may get in all the same. */
function Allowed({ opened, children }: { opened: Endpoint; children: ReactNode }) {
  const t = useT()
  const sources = opened.opens?.sources
  return (
    <GroupRow
      title={t("internet.allowed")}
      sub={
        <>
          <span className="wrap-anywhere">
            {sources ? t("common.list", rangesOf(opened)) : t("internet.anyIp")}
          </span>
          {sources && !sources.enforced ? (
            <span className="block text-fail-strong">{t("internet.notEnforced")}</span>
          ) : null}
        </>
      }
    >
      {children}
    </GroupRow>
  )
}

/** Opens it, or changes the port and the addresses that may connect. */
function OpenForm({
  project,
  root,
  title,
  inside,
  secret,
  opening,
  opened,
  onClose,
}: Store & { opening: Opening; opened: Endpoint | undefined; onClose: () => void }) {
  const t = useT()
  const step = usePlanStep(project, onClose)
  const limits = useQuery(clusterQuery).data?.limitsPortSources === true
  const [form, setForm] = useState(() => formOf(inside, opened))
  const wrong = problemsOf(form)
  const invalid = wrong.external || wrong.ranges.length > 0
  const heading = t("internet.formTitle", title)
  const review = () => {
    if (!invalid) step.plan({ title: heading, changes: [openChange(root, opening, form)] })
  }
  return (
    <PlanDrawer
      step={step}
      onClose={onClose}
      title={heading}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={review}
          disabled={invalid}
          label={opened ? undefined : t("internet.open")}
        />
      }
    >
      <ReviewForm onReview={review}>
        <Exposure
          anyone={form.ranges.trim() === ""}
          limits={limits}
          encrypted={opening.encrypted}
          secret={secret}
        />
        <FormField
          label={t("internet.external")}
          errors={wrong.external ? [t("add.problem.port.invalid")] : []}
        >
          <Input
            size="sm"
            mono
            inputMode="numeric"
            autoComplete="off"
            value={form.external}
            onChange={(event) => setForm({ ...form, external: event.target.value })}
            className="w-32"
          />
        </FormField>
        {limits || opened?.opens?.sources ? (
          <FormField
            label={t("internet.ranges")}
            hint={<RangesHint open={!!opened} />}
            errors={wrong.ranges.length > 0 ? [t("ip.bad", wrong.ranges.join(", "))] : []}
          >
            <Textarea
              mono
              rows={3}
              value={form.ranges}
              spellCheck={false}
              onChange={(event) => setForm({ ...form, ranges: event.target.value })}
            />
          </FormField>
        ) : null}
      </ReviewForm>
    </PlanDrawer>
  )
}

function RangesHint({ open }: { open: boolean }) {
  const t = useT()
  return (
    <>
      {t("internet.rangesHint")}
      {open ? <span className="block">{t("internet.keeps")}</span> : null}
    </>
  )
}

/** What is at risk once it is open. */
function Exposure({
  anyone,
  limits,
  encrypted,
  secret,
}: {
  anyone: boolean
  limits: boolean
  encrypted: boolean
  secret: Store["secret"]
}) {
  const t = useT()
  if (!anyone && encrypted) return null
  return (
    <Alert variant="warn" role="note">
      <WarningFillIcon aria-hidden="true" />
      <AlertTitle>{t(anyone ? "internet.anyone" : "internet.plain")}</AlertTitle>
      <AlertDescription>
        {anyone ? (
          <p>
            {t(`internet.only.${secret}`)}
            {t(limits ? "internet.suggestLimit" : "internet.noLimit")}
          </p>
        ) : null}
        {encrypted ? null : <p>{t(anyone ? "internet.plainNote" : "internet.plainRisk")}</p>}
      </AlertDescription>
    </Alert>
  )
}

/** The address outside, on an Overview while it is open. */
export function OutsideAddressFact({ project, inside }: { project: string; inside: Inside }) {
  const t = useT()
  const opened = useOpened(project, inside)
  const first = opened ? outsideOf(opened).addresses[0] : undefined
  if (!first) return null
  const address = `${first.host}:${first.port}`
  return (
    <OverviewFact label={t("internet.address")}>
      <FactValue>
        <Mono text={address} />
        <CopyButton value={address} of={t("internet.address")} />
      </FactValue>
    </OverviewFact>
  )
}
