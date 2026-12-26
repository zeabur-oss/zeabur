import { Section } from "@zeabur-oss/design-system/components/section"
import { StatusDot } from "@/components/status"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Card } from "@zeabur-oss/design-system/components/card"
// What a person must know or decide about a component's plan before it goes on.
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { DocsLink } from "@/components/docs-link"

import { YamlBlock } from "@/components/yaml"
import { useT, type Translate } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { failuresOf } from "@/model/component-plan"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"

/** The logs of a component's workload, or of the Job that installs it. */
export function LogsLink({ workload }: { workload: Schemas.ObjectReference }) {
  const t = useT()
  return (
    <Link
      {...serviceLink(workload.namespace ?? "default", workload, { tab: "logs" })}
      className={buttonVariants({ variant: "secondary" })}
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
      <Card>
        {steps.map((step) => (
          <StepFailure key={`${step.component}/${step.release}`} step={step} />
        ))}
        {checks.map((check) => (
          <ListRow
            as="div"
            key={`${check.component}/${check.name}`}
            leading={<StatusDot health="fail" />}
            title={t("components.checkFailed", check.component)}
            description={
              <div className="flex min-w-0 flex-col gap-0.5">
                {check.message ? (
                  <p className="break-words text-secondary" translate="no">
                    {check.message}
                  </p>
                ) : null}
                <p className="text-pretty text-secondary">{check.advice}</p>
              </div>
            }
          />
        ))}
      </Card>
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
      <ListRow
        as="div"
        leading={<StatusDot health="warn" />}
        title={t("components.chart.outside")}
        actions={log}
        description={
          <p className="text-pretty text-secondary">{t("components.chart.outsideNext")}</p>
        }
      />
    )
  const { title, body } = causeOf(t, step)
  return (
    <ListRow
      as="div"
      leading={<StatusDot health="fail" />}
      title={title}
      actions={log}
      description={body ? <p className="text-pretty break-words text-secondary">{body}</p> : null}
    />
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
    <Section level={3} id="component-conflicts" title={t("components.conflicts", conflicts.length)}>
      <Card>
        {conflicts.map(({ write, conflict }) => (
          <ListRow
            as="div"
            key={`${write.namespace ?? ""}/${write.kind}/${write.name}/${conflict.field}`}
            title={
              <p className="type-mono break-all text-main" translate="no">
                {conflict.field}
              </p>
            }
            description={
              <>
                <p>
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
              </>
            }
          />
        ))}
        {controllers.size > 0 ? (
          <ListRow
            as="div"
            leading={<StatusDot health="warn" />}
            title={t("components.conflictController", t("common.list", [...controllers]))}
            description={
              <p className="text-pretty text-secondary">{t("components.conflictControllerNext")}</p>
            }
          />
        ) : null}
      </Card>
      {optional ? (
        <p className="type-meta text-secondary">{t("components.conflictOptional")}</p>
      ) : null}
    </Section>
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

/** `nameOf`: the product name of a component. */
export function Warnings({
  warnings,
  nameOf,
}: {
  warnings: Schemas.ComponentWarning[]
  nameOf: (id: string) => string
}) {
  const t = useT()
  if (warnings.length === 0) return null
  return (
    <Card>
      {warnings.map((warning) => {
        const { title, body } = warningWords(t, warning, nameOf(warning.component))
        return (
          <ListRow
            as="div"
            key={`${warning.type}/${warning.component}`}
            leading={<StatusDot health="warn" />}
            title={title}
            description={body ? <div className="text-pretty text-secondary">{body}</div> : null}
          />
        )
      })}
    </Card>
  )
}
