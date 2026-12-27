// What a person must know or decide about a component's plan before it goes on.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { catalogQuery } from "@/api/queries"
import { Problem } from "@/components/problem"
import { DocsLink } from "@/components/docs-link"
import { Entry, Sheet } from "@/components/section"
import { YamlBlock } from "@/components/yaml"
import { useI18n, useT, type Translate, useSentence } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { catalogCopyNotice } from "@/model/component-list"
import { differences, pathsOf, valueIn } from "@/model/component-settings"
import { inputWords, type TemplateInput } from "@/model/inputs"
import { failuresOf, givenLayer, type Values } from "@/model/component-plan"
import { cn } from "@/lib/utils"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"

export function CatalogCopy() {
  const t = useT()
  const { data } = useQuery(catalogQuery)
  if (data?.cacheError && data.copyUnavailable !== "disabled-by-admin")
    return (
      <p className="type-meta text-secondary">{t("components.catalogInMemory", data.cacheError)}</p>
    )
  const notice = catalogCopyNotice(data?.copyUnavailable)
  return notice ? <p className="type-meta text-secondary">{t(notice)}</p> : null
}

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

/** Why an install or a removal stopped, what to check, and the log that says more. */
export function Failures({ plan }: { plan: Schemas.ComponentPlan }) {
  const t = useT()
  const { steps, checks } = failuresOf(plan)
  if (steps.length + checks.length === 0) return null
  return (
    <div className="flex flex-col gap-2">
      <Sheet>
        {steps.map((step) => (
          <StepFailure key={`${step.component}/${step.release}`} step={step} />
        ))}
        {checks.map((check) => (
          <Entry
            key={`${check.component}/${check.name}`}
            health="fail"
            title={t("components.checkFailed", check.component)}
          >
            {check.message ? (
              <p className="break-words text-secondary" translate="no">
                {check.message}
              </p>
            ) : null}
            <p className="text-pretty text-secondary">{check.advice}</p>
          </Entry>
        ))}
      </Sheet>
      <DocsLink page="cluster/components" anchor={t("components.chart.anchor")}>
        {t("components.chart.help")}
      </DocsLink>
    </div>
  )
}

function StepFailure({ step }: { step: Schemas.ComponentStep }) {
  const t = useT()
  const { chart } = step
  // The Pod that `gone` names has no log any more.
  const log =
    chart?.job && chart.job.failure !== "gone" ? (
      <LogsLink workload={{ ...chart.job, kind: "Job" }} />
    ) : null
  if (chart?.deployedOutside)
    return (
      <Entry health="warn" title={t("components.chart.outside")} action={log}>
        <p className="text-pretty text-secondary">{t("components.chart.outsideNext")}</p>
      </Entry>
    )
  const { title, body } = causeOf(t, step)
  return (
    <Entry health="fail" title={title} action={log}>
      {body ? <p className="text-pretty break-words text-secondary">{body}</p> : null}
    </Entry>
  )
}

/** The cause the installer's Pod shows and what to check, else what the step says. */
function causeOf(t: Translate, { component, chart, message }: Schemas.ComponentStep) {
  const failure = chart?.job?.failure
  return failure
    ? {
        title: t(`components.chart.failure.${failure}`),
        body: t(`components.chart.check.${failure}`),
      }
    : { title: t("components.stepFailed", component), body: message }
}

/** The settings that somebody else changed meanwhile. */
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
