// What happens after a push or an upload: whether a new build goes live, and whether the agent plans
// again. Each switch plans at once.
import { useQuery } from "@tanstack/react-query"
import type { ReactNode } from "react"

import { capabilitiesQuery } from "@/api/queries"
import { GateTip, useHereGate } from "@/components/gate"
import { InstallAlert } from "@/components/install-alert"
import { usePlanner } from "@/components/plan/planner"
import { Sheet } from "@/components/section"
import { useT } from "@/i18n"
import { foreignPolicy, newBuildsUpdate, takesNewBuilds, type Build } from "@/model/builds"
import { missingKeel } from "@/model/git-service"
import { isTask, type Service } from "@/model/service"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Switch } from "@zeabur-oss/design-system/components/switch"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

type Plan = ReturnType<typeof usePlanner>["plan"]

export function BuildSwitches({
  project,
  service,
  build,
  keelWebhook,
}: {
  project: string
  service: Service
  build: Build
  keelWebhook: string
}) {
  const planner = usePlanner(project, undefined, true)
  const automatic = !isTask(service.kind)
  const agent = build.builder === "agent"
  if (!automatic && !agent) return null
  return (
    <Sheet>
      {automatic ? (
        <AutoUpdate
          service={service}
          build={build}
          keelWebhook={keelWebhook}
          managed={service.provenance.tool ?? undefined}
          plan={planner.plan}
        />
      ) : null}
      {agent ? <FreshPlan build={build} plan={planner.plan} /> : null}
      {planner.dialog}
    </Sheet>
  )
}

function Row({
  id,
  label,
  hint,
  control,
}: {
  id: string
  label: string
  hint: string
  control: ReactNode
}) {
  return (
    <div className="flex items-start gap-3 px-5 py-4">
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <h3 id={id} className="text-sm font-medium">
          {label}
        </h3>
        <p className="text-sm text-secondary">{hint}</p>
      </div>
      {control}
    </div>
  )
}

function AutoUpdate({
  service,
  build,
  keelWebhook,
  managed,
  plan,
}: {
  service: Service
  build: Build
  keelWebhook: string
  managed?: string
  plan: Plan
}) {
  const t = useT()
  const toggleGate = useHereGate("changeServices")
  const capabilities = useQuery({ ...capabilitiesQuery, retry: false })
  const missing = missingKeel(capabilities.data?.items)
  const on = takesNewBuilds(service)
  const policy = foreignPolicy(service)
  const toggle = (enabled: boolean) =>
    plan({
      title: t(enabled ? "title.autoUpdateOn" : "title.autoUpdateOff", service.name),
      changes: [
        {
          op: "autoUpdate",
          workload: { kind: service.kind, name: service.name },
          update: newBuildsUpdate(build, enabled, keelWebhook),
        },
      ],
    })
  const control = (
    <Switch
      checked={on}
      disabled={!!managed || (!!missing && !on)}
      onCheckedChange={toggle}
      aria-labelledby={`auto-update-${build.name}`}
    />
  )
  return (
    <div>
      <Row
        id={`auto-update-${build.name}`}
        label={t("builds.autoUpdate")}
        hint={policy ? t("builds.autoUpdatePolicy", policy) : t("builds.autoUpdateHint")}
        control={
          managed ? (
            <Tooltip content={t("builds.managedDeploy", managed)}>
              <span>{control}</span>
            </Tooltip>
          ) : (
            <GateTip gate={toggleGate}>{control}</GateTip>
          )
        }
      />
      {missing ? (
        <div className="px-5 pb-4">
          {missing.install ? (
            <InstallAlert
              variant="info"
              text={t("builds.keelMissing")}
              components={[missing.install]}
            />
          ) : (
            <Alert variant="info">
              <AlertDescription>{t("builds.keelUnavailable")}</AlertDescription>
            </Alert>
          )}
        </div>
      ) : null}
    </div>
  )
}

/** The switch that makes every build plan again. */
function FreshPlan({ build, plan }: { build: Build; plan: Plan }) {
  const t = useT()
  const gate = useHereGate("build")
  const toggle = (fresh: boolean) =>
    plan({
      title: t(fresh ? "title.freshPlanOn" : "title.freshPlanOff", build.name),
      changes: [{ op: "buildOptions", build: build.name, freshPlan: fresh }],
    })
  return (
    <Row
      id={`fresh-${build.name}`}
      label={t("builds.agent.fresh")}
      hint={t("builds.agent.freshHint")}
      control={
        <GateTip gate={gate}>
          <Switch
            checked={!!build.freshPlan}
            onCheckedChange={toggle}
            aria-labelledby={`fresh-${build.name}`}
          />
        </GateTip>
      }
    />
  )
}
