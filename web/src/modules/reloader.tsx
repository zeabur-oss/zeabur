import { useQuery } from "@tanstack/react-query"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { configReloadQuery } from "@/api/queries"
import { useHold } from "@/components/plan/draft"
import { useEdit } from "@/components/plan/use-edit"
import { SettingSwitch, useReadOnly } from "@/components/setting-rows"
import { useT } from "@/i18n"
import type { Service } from "@/model/service"
import type { ServiceSettingsProps, ServiceSettingsSection } from "@/modules/service-settings"

/** Reloader as the setting words it, from the server's health: none when it could not be read. */
const reloaderState = (data?: Schemas.ConfigReloadView) => {
  if (!data) return undefined
  if (data.health == null) return "unknown"
  if (data.health === "ok") return "running"
  return data.health === "idle" ? "notInstalled" : "stopped"
}

/** Whether Stakater Reloader replaces the service's pods when a ConfigMap or Secret it reads
 * changes: the workload's `reloader.stakater.com/auto` annotation. */
function ConfigReloadSetting({ service }: ServiceSettingsProps) {
  const t = useT()
  const readOnly = useReadOnly()
  const cluster = useQuery(configReloadQuery)
  const reload = service.configReload
  const { before, value: on, set, applied } = useEdit(reload?.auto ?? false)
  const workload = { kind: service.kind, name: service.name }
  useHold(
    "config-reload",
    !readOnly && on !== before
      ? {
          changes: [{ op: "configReload", workload, enabled: on }],
          said: [t(on ? "draft.turnOn" : "draft.turnOff", t("reload.switch"))],
          scope: { ops: ["configReload"], workload },
          applied,
        }
      : undefined,
  )
  const state = reloaderState(cluster.data)
  const idle = state === "notInstalled" || state === "stopped"
  return (
    <SettingSwitch
      label={t("reload.switch")}
      hint={
        <>
          {on ? t("reload.on") : t("reload.hint")}
          {on && idle ? (
            <span className="block text-warn-strong">{t(`reload.${state}`)}</span>
          ) : null}
          <How named={[...(reload?.configMaps ?? []), ...(reload?.secrets ?? [])]} state={state} />
        </>
      }
      checked={on}
      onChange={set}
    />
  )
}

/** What restarts the service, and whether it runs in this cluster. */
function How({ named, state }: { named: string[]; state: ReturnType<typeof reloaderState> }) {
  const t = useT()
  return (
    <Collapsible>
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {t("reload.how")}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className="flex max-w-prose flex-col gap-1 pt-1">
          <p>{t("reload.mechanism")}</p>
          {named.length > 0 ? <p>{t("reload.named", t("common.list", named))}</p> : null}
          {state === "unknown" ? <p>{t("reload.unknown")}</p> : null}
          {state === "running" ? <p>{t("reload.running")}</p> : null}
        </div>
      </CollapsibleContent>
    </Collapsible>
  )
}

const longRunning = (service: Service) =>
  service.kind === "Deployment" || service.kind === "StatefulSet" || service.kind === "DaemonSet"

export const reloaderSection: ServiceSettingsSection = {
  module: "reloader",
  title: "reload.switch",
  applies: longRunning,
  Section: ConfigReloadSetting,
}
