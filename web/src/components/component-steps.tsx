// What an install or a removal writes, step by step, and its health checks.

import type { Schemas } from "@/api/client"
import { KubeWarnings } from "@/components/plan/kube-warnings"
import { Sheet } from "@/components/section"
import { StatusPill } from "@/components/status"
import { YamlBlock } from "@/components/yaml"
import { useI18n, useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { formatTime } from "@/lib/format"

import { progressHealth } from "@/model/component-list"
import { repeatsUpgrade } from "@/model/component-plan"

const health = {
  pending: "idle",
  waiting: "progress",
  ready: "ok",
  failed: "fail",
} as const

type Summary = { title: string; nameOf: (id: string) => string }

/** The steps in order, then the checks that follow them. */
export function ComponentSteps({
  plan,
  summary,
}: {
  plan: Schemas.ComponentPlan
  summary?: Summary
}) {
  const t = useT()
  return (
    <div className="flex flex-col gap-5">
      <section className="flex flex-col gap-2">
        <h3 className="type-body font-medium text-main">{t("components.steps")}</h3>
        <Sheet>
          <ol className="divide-y divide-v2-border">
            {plan.steps.map((step, index) => (
              <Step key={step.id} index={index} step={step} plan={plan} summary={summary} />
            ))}
          </ol>
        </Sheet>
      </section>
      {plan.checks.length > 0 ? (
        <section className="flex flex-col gap-2">
          <h3 className="type-body font-medium text-main">{t("components.checks")}</h3>
          <Sheet>
            <ul className="divide-y divide-v2-border">
              {plan.checks.map((check, index) => (
                <Check
                  key={`${check.component}/${check.name}`}
                  check={check}
                  index={index}
                  plan={plan}
                  summary={summary}
                />
              ))}
            </ul>
          </Sheet>
        </section>
      ) : null}
    </div>
  )
}

/** Several steps of one component have the same name, so the release tells them apart. */
function stepName(step: Schemas.ComponentStep, plan: Schemas.ComponentPlan, summary?: Summary) {
  const { component, release } = step
  const alone = plan.steps.filter((other) => other.component === component).length === 1
  const name = summary?.nameOf(component) ?? component
  return release === component || (summary && alone) ? [name] : [name, release]
}

function Step({
  index,
  step,
  plan,
  summary,
}: {
  index: number
  summary?: Summary
  step: Schemas.ComponentStep
  plan: Schemas.ComponentPlan
}) {
  const t = useT()
  const current = summary && plan.progress.step === step.id && !plan.progress.check
  return (
    <li className="flex flex-col gap-2 px-5 py-3 type-body">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <span className="min-w-0 font-medium break-words text-main" translate="no">
          {summary ? `${index + 1}. ` : null}
          {stepName(step, plan, summary).join(t("common.sep"))}
        </span>
        <StatusPill
          health={current ? progressHealth[plan.progress.verdict] : health[step.state]}
          size="sm"
        >
          {current ? summary.title : t(`components.state.${step.state}`)}
        </StatusPill>
      </div>
      {summary ? null : <StepDetails step={step} plan={plan} />}
    </li>
  )
}

function StepDetails({ step, plan }: { step: Schemas.ComponentStep; plan: Schemas.ComponentPlan }) {
  return (
    <>
      {step.message && !repeatsUpgrade(plan, step) ? (
        <p className="type-meta text-pretty break-words text-destructive">{step.message}</p>
      ) : null}
      <WaitsFor awaited={step.waitsFor} />
      {step.chart ? <ChartState chart={step.chart} /> : null}
      <ul className="flex flex-col gap-1 text-secondary">
        {step.writes.map((write) => (
          <StepWrite
            key={`${write.namespace ?? ""}/${write.kind}/${write.name}`}
            write={write}
            removal={plan.action === "remove"}
          />
        ))}
      </ul>
    </>
  )
}

/** The object that a step or check in progress waits for. */
function WaitsFor({ awaited }: { awaited?: Schemas.Awaited | null }) {
  const t = useT()
  if (!awaited) return null
  return (
    <p className="type-meta break-words text-secondary">
      {t(
        "components.waitsFor",
        [
          kindName(t, awaited.kind),
          [awaited.namespace, awaited.name].filter(Boolean).join("/"),
          awaited.reason,
        ]
          .filter(Boolean)
          .join(" "),
      )}
    </p>
  )
}

function StepWrite({ write, removal }: { write: Schemas.ObjectWrite; removal: boolean }) {
  return (
    <li className="flex flex-col gap-1">
      {write.yaml ? (
        <details>
          <summary className="cursor-pointer">
            <Written write={write} removal={removal} />
          </summary>
          <YamlBlock yaml={write.yaml} label={`${write.kind}/${write.name}`} className="mt-2" />
        </details>
      ) : (
        <span>
          <Written write={write} removal={removal} />
        </span>
      )}
      {write.warnings?.length ? (
        <ul className="flex flex-col gap-1">
          <KubeWarnings objects={[write]} />
        </ul>
      ) : null}
    </li>
  )
}

function Written({ write, removal }: { write: Schemas.ObjectWrite; removal: boolean }) {
  const t = useT()
  return (
    <>
      {removal ? <span className="mr-2 type-meta">{t(`components.op.${write.op}`)}</span> : null}
      <span>{kindName(t, write.kind)}</span>{" "}
      <span className="type-mono break-all text-main" translate="no">
        {write.name}
      </span>
      {write.namespace ? (
        <span className="ml-2 type-meta" translate="no">
          {write.namespace}
        </span>
      ) : null}
    </>
  )
}

/** The last installer attempt and the live release can disagree after a manual recovery. */
function ChartState({
  chart: { job, release, workloads, readyWorkloads },
}: {
  chart: Schemas.ChartState
}) {
  const { t, locale } = useI18n()
  return (
    <dl className="grid grid-cols-pairs gap-x-4 gap-y-1 type-meta">
      {job ? (
        <>
          <dt className="text-secondary">{t("components.chart.job")}</dt>
          <dd>
            <span className="type-mono break-all" translate="no">
              {job.name}
            </span>
            {job.failedAt ? t("common.sep") + formatTime(job.failedAt, locale) : null}
          </dd>
        </>
      ) : null}
      {release ? <ReleaseStatus release={release} /> : null}
      {workloads > 0 ? (
        <>
          <dt className="text-secondary">{t("components.chart.workloads")}</dt>
          <dd>{t("components.chart.ready", readyWorkloads, workloads)}</dd>
        </>
      ) : null}
    </dl>
  )
}

const releaseWords = {
  failed: "components.state.failed",
  deployed: "components.chart.deployed",
} as const

const known = (status: string): status is keyof typeof releaseWords => status in releaseWords

function ReleaseStatus({ release }: { release: Schemas.HelmRecord }) {
  const { t, locale } = useI18n()
  const { status, changedAt, revision } = release
  return (
    <>
      <dt className="text-secondary">{t("components.chart.release")}</dt>
      <dd>
        {[
          t("components.chart.revision", revision),
          known(status) ? t(releaseWords[status]) : status,
          ...(changedAt ? [t("components.chart.changedAt", formatTime(changedAt, locale))] : []),
        ].join(t("common.sep"))}
      </dd>
    </>
  )
}

function Check({
  check,
  index,
  plan,
  summary,
}: {
  index: number
  plan: Schemas.ComponentPlan
  summary?: Summary
  check: Schemas.ComponentCheck
}) {
  const t = useT()
  const current = summary && plan.progress.check === `${check.component}/${check.name}`
  return (
    <li className="flex flex-col gap-1 px-5 py-3">
      <div className="flex flex-wrap items-center gap-3">
        <span className="min-w-0 flex-1 break-words" translate="no">
          {summary ? `${index + 1}. ${summary.nameOf(check.component)}` : check.name}
        </span>
        <StatusPill
          health={current ? progressHealth[plan.progress.verdict] : health[check.state]}
          size="sm"
        >
          {current ? summary.title : t(`components.state.${check.state}`)}
        </StatusPill>
      </div>
      {summary ? null : (
        <>
          {check.message ? (
            <p className="type-meta text-pretty break-words text-destructive" translate="no">
              {check.message}
            </p>
          ) : null}
          <WaitsFor awaited={check.waitsFor} />
          {check.state === "failed" ? (
            <p className="type-meta text-pretty text-secondary">{check.advice}</p>
          ) : null}
        </>
      )}
    </li>
  )
}
