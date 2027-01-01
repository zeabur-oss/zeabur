import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { isTask, podRuns, type Service } from "@/model/service"

export type MenuService = (Service | Schemas.NodeServiceActions) & { showKind?: boolean }

export const serviceKey = (s: MenuService) => s.id + "@" + (s.createdAt ?? "")

type Named = Pick<Schemas.NodeWorkload, "namespace" | "kind" | "name">

const nameKey = (s: Named) => s.namespace + "/" + s.name

export function collidingNames(workloads: Named[], key = nameKey) {
  const seen = new Set<string>()
  const repeated = new Set<string>()
  for (const workload of workloads) {
    const name = key(workload)
    if (seen.has(name)) repeated.add(name)
    seen.add(name)
  }
  return (s: Named) => repeated.has(key(s))
}

export const menuName = (s: { name: string; kind: string; showKind?: boolean }, name = s.name) =>
  s.showKind ? name + " (" + s.kind + ")" : name

export const restartable = (s: MenuService) => !isTask(s.kind)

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
  const running = single && restartable(single)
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
    {
      id: "usage",
      section: "view",
      label: t("serviceMenu.usage"),
      fits: !!running,
    },
    {
      id: "terminal",
      section: "view",
      label: t("logs.openTerminal"),
      fits: rights.terminal && !!running && "pods" in single && single.pods.some(podRuns),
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
