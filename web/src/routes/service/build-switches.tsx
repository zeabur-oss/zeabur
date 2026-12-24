// What happens after a push or an upload: whether a new build goes live, and whether the agent plans
// again.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import { capabilitiesQuery } from "@/api/queries"
import { useHold } from "@/components/plan/draft"
import { SettingSwitch } from "@/components/setting-rows"
import { KeelRow } from "@/routes/service/keel-row"
import { useT } from "@/i18n"
import { foreignPolicy, newBuildsUpdate, takesNewBuilds, type Build } from "@/model/builds"
import { missingKeel } from "@/model/git-service"
import { isTask, type Service } from "@/model/service"

interface Props {
  build: Build
  /** The Build's name, when the service has several. */
  name?: string
}

export function BuildSwitches({
  service,
  keelWebhook,
  ...props
}: Props & { service: Service; keelWebhook: string }) {
  return (
    <>
      {isTask(service.kind) ? null : (
        <AutoUpdate service={service} keelWebhook={keelWebhook} {...props} />
      )}
      {props.build.builder === "agent" ? <FreshPlan service={service} {...props} /> : null}
    </>
  )
}

function AutoUpdate({
  service,
  build,
  name,
  keelWebhook,
}: Props & { service: Service; keelWebhook: string }) {
  const t = useT()
  const capabilities = useQuery({ ...capabilitiesQuery, retry: false })
  const missing = missingKeel(capabilities.data?.items)
  const now = takesNewBuilds(service)
  const [on, setOn] = useState(now)
  const policy = foreignPolicy(service)
  const workload = { kind: service.kind, name: service.name }
  useHold(
    `new-builds:${build.name}`,
    on === now
      ? undefined
      : {
          changes: [
            { op: "autoUpdate", workload, update: newBuildsUpdate(build, on, keelWebhook) },
          ],
          part: "build",
          said: [t(on ? "draft.turnOn" : "draft.turnOff", t("builds.autoUpdate"))],
          scope: { ops: ["autoUpdate"], workload },
        },
  )
  return (
    <>
      {missing && !now ? null : (
        <SettingSwitch
          label={t("builds.autoUpdate")}
          container={name}
          hint={policy ? t("builds.autoUpdatePolicy", policy) : t("builds.autoUpdateHint")}
          checked={on}
          onChange={setOn}
        />
      )}
      {missing ? (
        <KeelRow
          label={t(now ? "imageUpdates.keelLabel" : "builds.autoUpdate")}
          container={name}
          missing={t("builds.keelMissing")}
          unavailable={t("builds.keelUnavailable")}
          install={missing.install}
        />
      ) : null}
    </>
  )
}

/** The switch that makes every build plan again. */
function FreshPlan({ service, build, name }: Props & { service: Service }) {
  const t = useT()
  const now = !!build.freshPlan
  const [fresh, setFresh] = useState(now)
  useHold(
    `fresh-plan:${build.name}`,
    fresh === now
      ? undefined
      : {
          changes: [{ op: "buildOptions", build: build.name, freshPlan: fresh }],
          part: "build",
          said: [t(fresh ? "draft.turnOn" : "draft.turnOff", t("builds.agent.fresh"))],
          scope: { ops: ["buildOptions"], workload: { kind: service.kind, name: service.name } },
        },
  )
  return (
    <SettingSwitch
      label={t("builds.agent.fresh")}
      container={name}
      hint={t("builds.agent.freshHint")}
      checked={fresh}
      onChange={setFresh}
    />
  )
}
