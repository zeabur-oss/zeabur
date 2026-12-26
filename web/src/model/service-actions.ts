import type { Translate } from "@/i18n"
import { isTask, podRuns, type Service } from "@/model/service"

export const restartable = (s: Service) => !isTask(s.kind) && s.replicas?.desired !== 0

interface Rights {
  logs: boolean
  change?: string
  terminal?: string
}

export function serviceActions(
  t: Translate,
  services: Service[],
  rights: Rights,
  table: boolean,
  group?: string,
) {
  const single = group === undefined && services.length === 1 ? services[0] : undefined
  const writable = !rights.change
  const actions: {
    id: "logs" | "usage" | "terminal" | "restart" | "move" | "rename" | "yaml" | "tab" | "select"
    section: "view" | "change" | "open"
    label: string
    fits: boolean
    reason?: string
  }[] = [
    { id: "logs", section: "view", label: t("components.logs"), fits: !!single && rights.logs },
    { id: "usage", section: "view", label: t("serviceMenu.usage"), fits: !!single },
    {
      id: "terminal",
      section: "view",
      label: t("logs.openTerminal"),
      fits: !!single && !isTask(single.kind) && single.pods.some(podRuns),
      reason: rights.terminal,
    },
    {
      id: "restart",
      section: "change",
      label: t("ops.restart"),
      fits: services.some(restartable),
      reason: rights.change,
    },
    {
      id: "move",
      section: "change",
      label: t("serviceMenu.move"),
      fits: group === undefined,
      reason: rights.change,
    },
    {
      id: "rename",
      section: "change",
      label: t("serviceMenu.rename"),
      fits: !!group,
      reason: rights.change,
    },
    {
      id: "yaml",
      section: "change",
      label: t("gap.editYaml"),
      fits: !!single,
      reason: rights.change,
    },
    { id: "tab", section: "open", label: t("serviceMenu.tab"), fits: !!single },
    {
      id: "select",
      section: "open",
      label: t("serviceMenu.select"),
      fits: !!single && table && writable,
    },
  ]
  return actions.filter((a) => a.fits)
}
export type ActionId = ReturnType<typeof serviceActions>[number]["id"]
