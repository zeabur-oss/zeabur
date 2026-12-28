// What an install or a removal writes, step by step, and its health checks.
import { useEffect, useState } from "react"

import type { Schemas } from "@/api/client"
import { KubeWarnings } from "@/components/plan/kube-warnings"
import { Sheet } from "@/components/section"
import { StatusPill } from "@/components/status"
import { YamlBlock } from "@/components/yaml"
import { useI18n, useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { formatTime } from "@/lib/format"
import { useNow } from "@/lib/page-visible"
import { repeatsUpgrade } from "@/model/component-plan"

const health = {
  pending: "idle",
  waiting: "progress",
  ready: "ok",
  failed: "fail",
} as const

/** The steps in order, then the checks that follow them. */
export function ComponentSteps({ plan }: { plan: Schemas.ComponentPlan }) {
  const t = useT()
  return (
    <div className="flex flex-col gap-5">
      <section className="flex flex-col gap-2">
        <h3 className="type-body font-medium text-main">{t("components.steps")}</h3>
        <Sheet>
          <ol className="divide-y divide-v2-border">
            {plan.steps.map((step) => (
              <Step key={step.id} step={step} plan={plan} />
            ))}
          </ol>
        </Sheet>
      </section>
      {plan.checks.length > 0 ? (
        <section className="flex flex-col gap-2">
          <h3 className="type-body font-medium text-main">{t("components.checks")}</h3>
          <Sheet>
            <ul className="divide-y divide-v2-border">
              {plan.checks.map((check) => (
                <Check key={`${check.component}/${check.name}`} check={check} />
              ))}
            </ul>
          </Sheet>
        </section>
      ) : null}
    </div>
  )
}

function Step({ step, plan }: { step: Schemas.ComponentStep; plan: Schemas.ComponentPlan }) {
  const removal = plan.action === "remove"
  const t = useT()
  return (
    <li className="flex flex-col gap-2 px-5 py-3 type-body">
      <div className="flex items-center justify-between gap-3">
        <span className="min-w-0 font-medium break-words text-main" translate="no">
          {step.component}
          {step.component === step.release ? null : t("common.sep") + step.release}
        </span>
        <StatusPill health={health[step.state]} size="sm">
          {t(`components.state.${step.state}`)}
        </StatusPill>
      </div>
      {step.message && !repeatsUpgrade(plan, step) ? (
        <p className="type-meta text-pretty break-words text-destructive">{step.message}</p>
      ) : null}
      <StepProgress step={step} removal={removal} />
      {step.chart ? <ChartState chart={step.chart} /> : null}
      <ul className="flex flex-col gap-1 text-secondary">
        {step.writes.map((write) => (
          <StepWrite
            key={`${write.namespace ?? ""}/${write.kind}/${write.name}`}
            write={write}
            removal={removal}
          />
        ))}
      </ul>
    </li>
  )
}

/** The objects helm-controller installs and removes a chart with. */
const ofChart = new Set(["HelmChart", "Job"])

function StepProgress({ step, removal }: { step: Schemas.ComponentStep; removal: boolean }) {
  const t = useT()
  if (!step.waitsFor || !ofChart.has(step.waitsFor.kind))
    return <WaitsFor awaited={step.waitsFor} />
  const key = removal ? "components.removingChart" : "components.installingChart"
  return <p className="type-meta break-words text-secondary">{t(key, step.release)}</p>
}

/** The object that a step or check in progress waits for. */
function WaitsFor({ awaited }: { awaited?: Schemas.Awaited | null }) {
  const t = useT()
  if (!awaited) return null
  return (
    <p className="type-meta break-words text-secondary">
      {t("components.waitsFor", awaited.name ?? kindName(t, awaited.kind))}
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

/** A check's timeout counts from when it starts to wait: a component's checks start once its own
 * steps are ready, while the steps after it still wait. */
function Check({ check }: { check: Schemas.ComponentCheck }) {
  const t = useT()
  const waiting = check.state === "waiting"
  const [waitingSince, setWaitingSince] = useState<number>()
  useEffect(() => {
    if (waiting && waitingSince === undefined) setWaitingSince(Date.now())
  }, [waiting, waitingSince])
  const now = useNow(5_000, waiting)
  const late =
    waiting && waitingSince !== undefined && now - waitingSince > check.timeoutSeconds * 1000
  return (
    <li className="flex flex-col gap-1 px-5 py-3">
      <div className="flex items-center gap-3">
        <span className="min-w-0 flex-1 type-mono" translate="no">
          {check.name}
        </span>
        <StatusPill health={health[check.state]} size="sm">
          {t(`components.state.${check.state}`)}
        </StatusPill>
      </div>
      {check.message ? (
        <p className="type-meta text-pretty break-words text-destructive" translate="no">
          {check.message}
        </p>
      ) : null}
      <WaitsFor awaited={check.waitsFor} />
      {late || check.state === "failed" ? (
        <p className="type-meta text-pretty text-secondary">{check.advice}</p>
      ) : null}
    </li>
  )
}
