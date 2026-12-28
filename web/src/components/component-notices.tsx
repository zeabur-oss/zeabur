// What a person must know or decide about a component's plan before it goes on.
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { DetailsDisclosure } from "@/components/refused"
import { Problem } from "@/components/problem"
import { DocsLink } from "@/components/docs-link"
import { Entry, Sheet } from "@/components/section"
import { YamlBlock } from "@/components/yaml"
import { useI18n, useT, type Translate, useSentence } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { differences, pathsOf, valueIn } from "@/model/component-settings"
import { inputWords, type TemplateInput } from "@/model/inputs"
import { progressHealth } from "@/model/component-list"
import { givenLayer, type Values } from "@/model/component-plan"
import { cn } from "@/lib/utils"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"

/** The logs of a component's workload, or of the Job that installs it. */
export function LogsLink({ workload }: { workload: Schemas.ObjectReference }) {
  const t = useT()
  return (
    <Link
      {...serviceLink(workload.namespace ?? "default", workload, { tab: "logs" })}
      className={buttonVariants({ variant: "outline", size: "sm" })}
    >
      {t("components.logs")}
    </Link>
  )
}

/** The workload that keeps a component from working. */
export function NotReady({ workload }: { workload: Schemas.ObjectReference }) {
  const t = useT()
  return <span className="break-words">{t("components.notReady", workload.name)}</span>
}

type Progress = Schemas.ComponentProgress

function advice(t: Translate, p: Progress, outside: boolean) {
  if (outside) return t("components.chart.outsideNext")
  if (p.verdict === "resultUnknown" && p.unreadable?.length) return unreadable(t, p.unreadable)
  if (p.verdict === "needsInput") return t("components.next.input")
  if (p.next === "updateKubernetes") return t("components.next.updateKubernetes", p.retryFrom)
  if (p.next === "check") return checkCause(t, p.cause)
  return p.next && t(`components.next.${p.next}`)
}

function checkCause(t: Translate, cause: Progress["cause"]) {
  if (!cause || cause === "gone" || cause === "unreadable" || cause === "other")
    return t("components.next.check")
  return t(`components.chart.check.${cause}`)
}

function unreadable(t: Translate, items: NonNullable<Progress["unreadable"]>) {
  return t(
    "components.askAdmin",
    t(
      "common.list",
      items.map((item) => t(`components.unreadable.${item}`)),
    ),
  )
}

function ProgressDetails({ progress: p }: { progress: Progress }) {
  const t = useT()
  const target = p.waitsFor
  const object =
    target && [target.kind, [target.namespace, target.name].filter(Boolean).join("/")].join(" ")
  const missing =
    p.verdict !== "resultUnknown" && p.unreadable?.length ? unreadable(t, p.unreadable) : undefined
  const rows = [
    [t("components.step"), p.step],
    [t("components.check"), p.check],
    [t("components.chart.release"), p.release],
    [t("components.target"), object],
    [t("problem.reason"), target?.reason],
    [t("components.state.ready"), p.completed?.join(t("common.sep"))],
    [t("components.unread"), missing],
  ] as const
  if (!rows.some(([, value]) => value)) return null
  return (
    <DetailsDisclosure label={t("components.details")}>
      <dl className="grid grid-cols-pairs gap-x-3 gap-y-2 pt-2 type-meta">
        {rows.map(([label, value]) =>
          value ? (
            <div key={label} className="contents">
              <dt className="text-secondary">{label}</dt>
              <dd className="wrap-anywhere" translate="no">
                {value}
              </dd>
            </div>
          ) : null,
        )}
      </dl>
    </DetailsDisclosure>
  )
}

export function ProgressNotice({
  plan,
  title,
  onSettings,
}: {
  plan: Schemas.ComponentPlan
  title: string
  onSettings: () => void
}) {
  const t = useT()
  const p = plan.progress
  const chart = plan.steps.find((s) => s.id === p.step)?.chart
  const job = chart?.job
  const cause = p.cause
  const log =
    job &&
    cause &&
    !["gone", "unreadable", "imagePull"].includes(cause) &&
    !p.unreadable?.includes("log")
  const why = chart?.deployedOutside
    ? t("components.chart.outside")
    : cause && cause !== "unreadable" && t(`components.chart.failure.${cause}`)
  const next = advice(t, p, Boolean(chart?.deployedOutside))
  return (
    <Sheet>
      <Entry health={progressHealth[p.verdict]} title={title}>
        {why ? <p className="text-pretty">{why}</p> : null}
        {next ? <p className="text-pretty text-secondary">{next}</p> : null}
        {p.next === "changeSettings" ? (
          <div>
            <Button variant="outline" size="sm" onClick={onSettings}>
              {t("gap.openSettings")}
            </Button>
          </div>
        ) : null}
        {p.next === "updateKubernetes" ? (
          <DocsLink page="upgrade/steps" anchor={t("components.k3sAnchor")}>
            {t("components.k3sGuide")}
          </DocsLink>
        ) : null}
        {log ? (
          <div>
            <LogsLink workload={{ ...job, kind: "Job" }} />
          </div>
        ) : null}
        <ProgressDetails progress={p} />
      </Entry>
    </Sheet>
  )
}

export function ChangedSettings({
  base,
  current: { data, error },
  draft,
  saved,
}: {
  base: Schemas.ComponentPlan
  /** The plan without the draft, so that it shows what the cluster holds. */
  current: { data?: Schemas.ComponentPlan; error: Error | null }
  draft: Values
  /** A step was written before the refusal. */
  saved: boolean
}) {
  const t = useT()
  return (
    <Sheet>
      <Entry health="warn" title={t("sentence.problem.summary.componentSettingsChanged")}>
        {saved ? null : <p className="text-pretty text-secondary">{t("components.notSaved")}</p>}
        {error ? <Problem error={error} /> : null}
      </Entry>
      {data?.releases.map((release) => {
        const old = base.releases.find(
          (r) => r.component === release.component && r.release === release.release,
        )
        if (!old) return null
        return (
          <SettingValues
            key={`${release.component}/${release.release}`}
            release={release}
            inputs={data.forms[release.component]?.inputs ?? []}
            multiple={data.releases.length > 1}
            before={old.layer}
            draft={givenLayer(draft, old) ?? old.layer}
          />
        )
      })}
    </Sheet>
  )
}

/** What changed on the cluster since `before`, next to the person's own value where they set one. */
function SettingValues({
  release,
  inputs,
  multiple,
  before,
  draft,
}: {
  release: Schemas.ComponentRelease
  inputs: TemplateInput[]
  multiple: boolean
  before: Schemas.ComponentRelease["layer"]
  draft: Schemas.ComponentRelease["layer"]
}) {
  const t = useT()
  const { locale } = useI18n()
  return differences(before, release.layer).map((path) => {
    const key = JSON.stringify(path)
    const input = inputs.find((i) =>
      pathsOf(release, i.name).some((p) => JSON.stringify(p) === key),
    )
    const label = input ? inputWords(input, locale).label : path.join(".")
    const show = (layer: typeof draft) => {
      const set = valueIn(layer, path)
      const fallback = release.inline ? input?.schema.default : valueIn(release.catalog, path)
      return set === undefined ? fallback : set
    }
    const now = show(release.layer)
    const own = show(draft)
    const single = typeof now !== "object" && typeof own !== "object"
    const edited = differences(valueIn(before, path), valueIn(draft, path)).length > 0
    return (
      <div key={key} className="flex flex-col gap-2 px-5 py-4 type-body">
        <p className="break-words text-main">
          {multiple ? `${release.release}${t("common.sep")}${label}` : label}
        </p>
        <dl className={cn("grid gap-2", single ? "grid-cols-2" : "sm:grid-cols-2")}>
          <SettingValue label={t("components.conflictNow")} value={now} />
          {edited ? <SettingValue label={t("components.yourValue")} value={own} /> : null}
        </dl>
      </div>
    )
  })
}

function SettingValue({ label, value }: { label: string; value: unknown }) {
  const t = useT()
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <dt className="type-meta text-secondary">{label}</dt>
      <dd className="wrap-anywhere text-main">
        {typeof value === "object" ? (
          <YamlBlock yaml={JSON.stringify(value)} label={label} />
        ) : (
          plainValue(t, value)
        )}
      </dd>
    </div>
  )
}

function plainValue(t: Translate, value: unknown) {
  if (value === undefined) return t("components.notSet")
  if (typeof value === "boolean") return t(value ? "common.on" : "common.off")
  return value === "" ? '""' : String(value)
}

/** The fields that other tools set to other values. A controller sets its own again. */
export function Conflicts({
  writes,
  optional = false,
}: {
  writes: Schemas.ObjectWrite[]
  /** The component keeps running when the person decides nothing. */
  optional?: boolean
}) {
  const t = useT()
  if (writes.length === 0) return null
  const conflicts = writes.flatMap((write) =>
    (write.conflicts ?? []).map((conflict) => ({ write, conflict })),
  )
  const controllers = new Set(
    conflicts.filter((c) => c.conflict.controller).map((c) => c.conflict.manager),
  )
  return (
    <section aria-labelledby="component-conflicts" className="flex flex-col gap-2">
      <h3 id="component-conflicts" className="type-body font-medium text-main">
        {t("components.conflicts", conflicts.length)}
      </h3>
      <Sheet>
        {conflicts.map(({ write, conflict }) => (
          <div
            key={`${write.namespace ?? ""}/${write.kind}/${write.name}/${conflict.field}`}
            className="flex flex-col gap-2 px-5 py-4 type-body"
          >
            <p className="type-mono break-all text-main" translate="no">
              {conflict.field}
            </p>
            <p className="type-meta text-secondary">
              {t("components.conflictOwner", conflict.manager, `${write.kind}/${write.name}`)}
            </p>
            <div className="grid gap-2 sm:grid-cols-2">
              {conflict.now ? (
                <ConflictValue label={t("components.conflictNow")} yaml={conflict.now} />
              ) : null}
              {conflict.zeabur ? (
                <ConflictValue label={t("components.conflictZeabur")} yaml={conflict.zeabur} />
              ) : null}
            </div>
          </div>
        ))}
        {controllers.size > 0 ? (
          <Entry
            health="warn"
            title={t("components.conflictController", t("common.list", [...controllers]))}
          >
            <p className="text-pretty text-secondary">{t("components.conflictControllerNext")}</p>
          </Entry>
        ) : null}
      </Sheet>
      {optional ? (
        <p className="type-meta text-secondary">{t("components.conflictOptional")}</p>
      ) : null}
    </section>
  )
}

function ConflictValue({ label, yaml }: { label: string; yaml: string }) {
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <span className="type-meta text-secondary">{label}</span>
      <YamlBlock yaml={yaml} label={label} />
    </div>
  )
}

function warningWords(
  t: Translate,
  w: Schemas.ComponentWarning,
  name: string,
): { title: string; body?: ReactNode } {
  switch (w.type) {
    case "untested":
      return { title: t("components.untested", name) }
    case "privileged":
      return {
        title: t("components.rights"),
        body: t(w.level === "privileged" ? "components.rightsAll" : "components.rightsMore", name),
      }
    case "someNodes":
      return {
        title: t("components.someNodes", name, t("common.list", w.others), w.selected),
      }
    case "restarts":
      return { title: t("components.restarts", name), body: <Restarting {...w} /> }
    case "unchanged":
      return {
        title: t("components.unchanged", name),
        body: <YamlBlock yaml={w.values} label={name} />,
      }
  }
}

function Restarting({ databases }: { databases: Schemas.RestartingDatabase[] }) {
  const t = useT()
  return (
    <ul className="flex flex-col gap-1">
      {databases.map((d) => (
        <li key={`${d.namespace}/${d.name}`}>
          <span className="text-main" translate="no">{`${d.namespace}/${d.name}`}</span>
          {d.members <= 1 ? t("common.sep") + t("components.restartStops") : null}
        </li>
      ))}
    </ul>
  )
}

export function Permissions({ component }: { component: Schemas.Component }) {
  const { t, locale } = useI18n()
  return (
    <Collapsible>
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {t("components.permissionsDetail")}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <p className="pt-1.5 text-pretty text-secondary">
          {component.security[locale] ?? component.security.en}
        </p>
      </CollapsibleContent>
    </Collapsible>
  )
}

export function UpgradeWarning({ summary }: { summary: Schemas.Message }) {
  const t = useT()
  const sentence = useSentence()
  return (
    <Sheet>
      <Entry health="warn" title={sentence(summary)}>
        {summary.key === "problem.summary.veleroLocation" ? (
          <DocsLink page="upgrade/catalog-v4" anchor="velero">
            {t("components.moveLocation")}
          </DocsLink>
        ) : (
          <DocsLink page="upgrade/catalog-v4" anchor="zeabur-builder">
            {t("components.keepAgent")}
          </DocsLink>
        )}
      </Entry>
    </Sheet>
  )
}

/** `nameOf`: the product name of a component. */
export function Warnings({
  warnings,
  component,
  nameOf,
}: {
  warnings: Schemas.ComponentWarning[]
  component: Schemas.Component
  nameOf: (id: string) => string
}) {
  const t = useT()
  if (warnings.length === 0) return null
  return (
    <Sheet>
      {warnings.map((warning) => {
        const { title, body } = warningWords(t, warning, nameOf(warning.component))
        return (
          <Entry key={`${warning.type}/${warning.component}`} health="warn" title={title}>
            {body ? <div className="text-pretty text-secondary">{body}</div> : null}
            {warning.type === "privileged" && warning.component === component.id ? (
              <Permissions component={component} />
            ) : null}
          </Entry>
        )
      })}
    </Sheet>
  )
}
