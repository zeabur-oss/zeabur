// What happens after a push or an upload: whether a new build goes live.
import { useQuery } from "@tanstack/react-query"

import { capabilitiesQuery } from "@/api/queries/cluster"
import { saidSwitch, useHold } from "@/components/plan/draft"
import { useEdit } from "@/components/plan/use-edit"
import { ReadOnlySettings, SettingSwitch } from "@/components/setting-rows"
import { KeelRow } from "@/routes/service/keel-row"
import { useT } from "@/i18n"
import { foreignPolicy, newBuildsUpdate, takesNewBuilds, type Build } from "@/model/builds"
import { missingKeel } from "@/model/git-service"
import { isTask, type Service } from "@/model/service"

interface Props {
  service: Service
  build: Build
  /** The Build's name, when the service has several. */
  name?: string
  keelWebhook: string
}

/** The switch that deploys each new build. */
export function AutoDeploy({
  managed,
  ...props
}: Props & {
  /** Whether the workload cannot be changed here. */
  managed: boolean
}) {
  if (isTask(props.service.kind)) return null
  return (
    <ReadOnlySettings value={managed}>
      <AutoUpdate {...props} />
    </ReadOnlySettings>
  )
}

function AutoUpdate({ service, build, name, keelWebhook }: Props) {
  const t = useT()
  const capabilities = useQuery({ ...capabilitiesQuery, retry: false })
  const missing = missingKeel(capabilities.data?.items)
  const now = takesNewBuilds(service)
  const { before, value: on, set, applied } = useEdit(now)
  const policy = foreignPolicy(service)
  const workload = { kind: service.kind, name: service.name }
  useHold(
    `new-builds:${build.name}`,
    on === before
      ? undefined
      : {
          changes: [
            { op: "autoUpdate", workload, update: newBuildsUpdate(build, on, keelWebhook) },
          ],
          part: "build",
          said: [saidSwitch(t, t("builds.autoUpdate"), on)],
          scope: { ops: ["autoUpdate"], workload },
          applied,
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
          onChange={set}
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
