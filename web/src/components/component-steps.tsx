import { Facts, Fact } from "@zeabur-oss/design-system/components/facts"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import {
  Collapsible,
  CollapsibleTrigger,
  CollapsibleContent,
} from "@zeabur-oss/design-system/components/collapsible"
import { Section } from "@zeabur-oss/design-system/components/section"
import { Card } from "@zeabur-oss/design-system/components/card"
// What an install or a removal writes, step by step, and its health checks.
import { useEffect, useState } from "react"

import type { Schemas } from "@/api/client"
import { KubeWarnings } from "@/components/plan/kube-warnings"

import { StatusPill } from "@/components/status"
import { YamlBlock } from "@/components/yaml"
import { useI18n, useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { formatTime } from "@/lib/format"
import { useNow } from "@/lib/page-visible"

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
      <Section level={3} title={t("components.steps")}>
        <Card>
          <ol className="divide-y divide-rule">
            {plan.steps.map((step) => (
              <Step key={step.id} step={step} removal={plan.action === "remove"} />
            ))}
          </ol>
        </Card>
      </Section>
      {plan.checks.length > 0 ? (
        <Section level={3} title={t("components.checks")}>
          <Card>
            <ul className="divide-y divide-rule">
              {plan.checks.map((check) => (
                <Check key={`${check.component}/${check.name}`} check={check} />
              ))}
            </ul>
          </Card>
        </Section>
      ) : null}
    </div>
  )
}

function Step({ step, removal }: { step: Schemas.ComponentStep; removal: boolean }) {
  const t = useT()
  return (
    <ListRow
      title={
        <div className="flex items-center justify-between gap-3">
          <span className="min-w-0 font-medium break-words text-main" translate="no">
            {step.component}
            {step.component === step.release ? null : t("common.sep") + step.release}
          </span>
          <StatusPill health={health[step.state]}>{t(`components.state.${step.state}`)}</StatusPill>
        </div>
      }
      description={
        <div className="flex flex-col gap-1">
          {step.message ? (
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
        </div>
      }
    />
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
        <Collapsible>
          <CollapsibleTrigger>
            <Written write={write} removal={removal} />
          </CollapsibleTrigger>
          <CollapsibleContent>
            <YamlBlock yaml={write.yaml} label={`${write.kind}/${write.name}`} className="mt-2" />
          </CollapsibleContent>
        </Collapsible>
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
    <Facts>
      {job ? (
        <Fact label={t("components.chart.job")}>
          <span className="type-mono break-all" translate="no">
            {job.name}
          </span>
          {job.failedAt ? t("common.sep") + formatTime(job.failedAt, locale) : null}
        </Fact>
      ) : null}
      {release ? <ReleaseStatus release={release} /> : null}
      {workloads > 0 ? (
        <Fact label={t("components.chart.workloads")}>
          {t("components.chart.ready", readyWorkloads, workloads)}
        </Fact>
      ) : null}
    </Facts>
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
    <Fact label={t("components.chart.release")}>
      {[
        t("components.chart.revision", revision),
        known(status) ? t(releaseWords[status]) : status,
        ...(changedAt ? [t("components.chart.changedAt", formatTime(changedAt, locale))] : []),
      ].join(t("common.sep"))}
    </Fact>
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
    <ListRow
      title={
        <div className="flex items-center justify-between gap-3">
          <span className="min-w-0 flex-1 type-mono" translate="no">
            {check.name}
          </span>
          <StatusPill health={health[check.state]}>
            {t(`components.state.${check.state}`)}
          </StatusPill>
        </div>
      }
      description={
        <div className="flex flex-col gap-1">
          {check.message ? (
            <p className="type-meta text-pretty break-words text-destructive" translate="no">
              {check.message}
            </p>
          ) : null}
          <WaitsFor awaited={check.waitsFor} />
          {late || check.state === "failed" ? (
            <p className="type-meta text-pretty text-secondary">{check.advice}</p>
          ) : null}
        </div>
      }
    />
  )
}
