import { useQuery } from "@tanstack/react-query"
import { useRouter } from "@tanstack/react-router"
import {
  createContext,
  use,
  useState,
  type ReactNode,
  type MouseEvent,
  type KeyboardEvent,
} from "react"
import RestartIcon from "~icons/ph/arrow-clockwise"
import TabIcon from "~icons/ph/arrow-square-out"
import UsageIcon from "~icons/ph/chart-bar"
import SelectIcon from "~icons/ph/check-square"
import CodeIcon from "~icons/ph/code"
import MoveIcon from "~icons/ph/folder-simple"
import RenameIcon from "~icons/ph/pencil-simple"
import TerminalIcon from "~icons/ph/terminal-window"
import LogsIcon from "~icons/ph/text-align-left"

import { logsReadable } from "@/api/logs-access"
import { namespaceQuery } from "@/api/queries"
import { useGateReason, useGates } from "@/components/gate"
import { useOpenTerminal } from "@/components/open-terminal"
import { usePlanner } from "@/components/plan/planner"
import { contextPoint, PointMenu, useLongPress, type Point } from "@/components/point-menu"
import { MoveServices } from "@/components/shell/move-services"
import { useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import type { Service } from "@/model/service"
import { serviceActions, type ActionId } from "@/model/service-actions"
import { restartAll } from "@/components/plan/restart"

const icons = {
  logs: LogsIcon,
  usage: UsageIcon,
  terminal: TerminalIcon,
  restart: RestartIcon,
  move: MoveIcon,
  rename: RenameIcon,
  yaml: CodeIcon,
  tab: TabIcon,
  select: SelectIcon,
}

interface Target {
  services: Service[]
  group?: string
  select?: () => void
}
interface Opening extends Point, Target {
  focus: HTMLElement
  align: "start" | "end"
}

function useActions(project: string) {
  const t = useT()
  const gates = useGates(project)
  const reason = useGateReason()
  const namespace = useQuery(namespaceQuery(project))
  const rights = {
    logs: logsReadable(namespace.data),
    change: reason(gates("changeServices")),
    terminal: reason(gates("openTerminal")),
  }
  const router = useRouter()
  const terminal = useOpenTerminal()
  const planner = usePlanner(project, undefined, true)
  const [moving, move] = useState<Target>()
  const items = (target: Target) => {
    const { services, group, select } = target
    const [one] = services
    if (!one) return []
    const go = (tab: "logs" | "usage" | "yaml") =>
      void router.navigate(serviceLink(project, one, { tab }))
    const run: Record<ActionId, () => void> = {
      logs: () => go("logs"),
      usage: () => go("usage"),
      terminal: () => terminal.service(project, one),
      restart: () => planner.plan(restartAll(t, services, true)),
      move: () => move(target),
      rename: () => move(target),
      yaml: () => go("yaml"),
      tab: () =>
        window.open(router.buildLocation(serviceLink(project, one)).href, "_blank", "noopener"),
      select: () => select?.(),
    }
    return serviceActions(t, services, rights, !!select, group).map((action) => ({
      ...action,
      icon: icons[action.id],
      run: run[action.id],
      takesFocus: action.section === "change" && action.id !== "yaml",
    }))
  }
  return { items, change: !namespace.isPending && !rights.change, moving, move, planner }
}

const MenuContext = createContext<{
  show: (opening: Opening) => void
  change: boolean
  items: ReturnType<typeof useActions>["items"]
} | null>(null)

export function ServiceMenus({
  project,
  services,
  children,
}: {
  project: string
  services: Service[]
  children: ReactNode
}) {
  const [opened, show] = useState<Opening>()
  const { items, change, moving, move, planner } = useActions(project)
  const actions = opened && items(opened)
  const groups = ["view", "change", "open"].map(
    (section) => actions?.filter((a) => a.section === section) ?? [],
  )
  return (
    <MenuContext value={{ show, change, items }}>
      {children}
      <PointMenu
        opened={opened && actions?.length ? { ...opened, groups } : undefined}
        onClose={() => show(undefined)}
        focusAfter={() => opened?.focus ?? null}
      />
      {moving && change ? (
        <MoveServices
          services={services}
          selected={moving.services}
          rename={moving.group}
          close={() => move(undefined)}
          save={(ask) => {
            move(undefined)
            planner.plan(ask)
          }}
        />
      ) : null}
      {planner.dialog}
    </MenuContext>
  )
}

export function useServiceMenus() {
  const menu = use(MenuContext)
  if (!menu) throw new Error("Missing ServiceMenus")
  return menu
}

export function useServiceMenu(target: Target) {
  const { show } = useServiceMenus()
  const open = (focus: HTMLElement, point?: Point) => {
    const { right, bottom } = focus.getBoundingClientRect()
    show({
      ...target,
      focus,
      ...(point ?? { x: right, y: bottom }),
      align: point ? "start" : "end",
    })
  }
  const [pressTarget] = useState<{ focus?: HTMLElement }>(() => ({}))
  const press = useLongPress((point) => {
    if (pressTarget.focus) open(pressTarget.focus, point)
  })
  const focusOf = (event: MouseEvent | KeyboardEvent | React.PointerEvent) => {
    const el = event.target as Element
    return (
      el.closest<HTMLElement>("button,a,[role=checkbox]") ??
      event.currentTarget.querySelector<HTMLElement>("a,button") ??
      (event.currentTarget as HTMLElement)
    )
  }
  return {
    button: (e: MouseEvent<HTMLButtonElement>) => open(e.currentTarget),
    handlers: {
      ...press.handlers,
      onPointerDown: (event: React.PointerEvent) => {
        pressTarget.focus = focusOf(event)
        press.handlers.onPointerDown(event)
      },
      onClickCapture: (event: MouseEvent) => {
        if (press.ended() && event.detail) {
          event.preventDefault()
          event.stopPropagation()
        }
      },
      onContextMenu: (event: MouseEvent) => open(focusOf(event), contextPoint(event)),
      onKeyDown: (event: KeyboardEvent) => {
        if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
          event.preventDefault()
          event.stopPropagation()
          open(focusOf(event))
        }
      },
    },
  }
}
