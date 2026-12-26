import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { isTask, podRuns, type Service } from "@/model/service"

export type MenuService = Service | Schemas.NodeServiceActions

export const restartable = (s: MenuService) => !isTask(s.kind) && s.replicas?.desired !== 0

interface Rights {
  logs: boolean
  change: boolean
  terminal: boolean
}

export function serviceActions(
  t: Translate,
  services: MenuService[],
  rights: Rights,
  table: boolean,
  group?: string,
) {
  const single = group === undefined && services.length === 1 ? services[0] : undefined
  const server = services[0] && "canChange" in services[0]
  const actions: {
    id:
      | "logs"
      | "usage"
      | "terminal"
      | "restart"
      | "limits"
      | "move"
      | "rename"
      | "yaml"
      | "tab"
      | "select"
    section: "view" | "change" | "open"
    label: string
    fits: boolean
  }[] = [
    { id: "logs", section: "view", label: t("components.logs"), fits: !!single && rights.logs },
    { id: "usage", section: "view", label: t("serviceMenu.usage"), fits: !!single },
    {
      id: "terminal",
      section: "view",
      label: t("logs.openTerminal"),
      fits:
        rights.terminal &&
        !!single &&
        "pods" in single &&
        !isTask(single.kind) &&
        single.pods.some(podRuns),
    },
    {
      id: "restart",
      section: "change",
      label: t("ops.restart"),
      fits: rights.change && services.some(restartable),
    },
    {
      id: "limits",
      section: "change",
      label: t("server.services.limits"),
      fits: !!server && !!single && rights.change && single.kind !== "Job",
    },
    {
      id: "move",
      section: "change",
      label: t("serviceMenu.move"),
      fits: !server && rights.change && group === undefined,
    },
    {
      id: "rename",
      section: "change",
      label: t("serviceMenu.rename"),
      fits: rights.change && !!group,
    },
    {
      id: "yaml",
      section: "change",
      label: t("gap.editYaml"),
      fits: !server && rights.change && !!single,
    },
    { id: "tab", section: "open", label: t("serviceMenu.tab"), fits: !!single },
    {
      id: "select",
      section: "open",
      label: t("serviceMenu.select"),
      fits: !!single && table && rights.change,
    },
  ]
  return actions.filter((a) => a.fits)
}
export type ActionId = ReturnType<typeof serviceActions>[number]["id"]
