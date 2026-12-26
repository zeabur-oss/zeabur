import DotsIcon from "~icons/ph/dots-three"
import { Button } from "@zeabur-oss/design-system/components/button"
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
import LimitsIcon from "~icons/ph/sliders-horizontal"
import RenameIcon from "~icons/ph/pencil-simple"
import TerminalIcon from "~icons/ph/terminal-window"
import LogsIcon from "~icons/ph/text-align-left"

import { logsReadable } from "@/api/logs-access"
import { namespaceQuery } from "@/api/queries"
import { useGates } from "@/components/gate"
import { useOpenTerminal } from "@/components/open-terminal"
import { useRestart } from "@/components/plan/restart-projects"
import { contextPoint, PointMenu, useLongPress, type Point } from "@/components/point-menu"
import { MoveServices } from "@/components/shell/move-services"
import { useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import type { Service } from "@/model/service"
import {
  serviceActions,
  serviceKey,
  collidingNames,
  type MenuService,
  type ActionId,
} from "@/model/service-actions"

const icons = {
  logs: LogsIcon,
  usage: UsageIcon,
  terminal: TerminalIcon,
  restart: RestartIcon,
  limits: LimitsIcon,
  move: MoveIcon,
  rename: RenameIcon,
  yaml: CodeIcon,
  tab: TabIcon,
  select: SelectIcon,
}

interface Target {
  services: MenuService[]
  group?: string
  select?: () => void
  databases?: string[]
  restarted?: (done: MenuService[]) => void
}
interface Opening extends Point, Target {
  focus: HTMLElement
  align: "start" | "end"
}

function useActions(
  current: (s: MenuService) => MenuService | undefined,
  project?: string,
  node?: string,
) {
  const t = useT()
  const gates = useGates(project)
  const namespace = useQuery({ ...namespaceQuery(project ?? ""), enabled: !!project })
  const rights = {
    logs: !!namespace.data && logsReadable(namespace.data),
    change: !!namespace.data && gates("changeServices").open,
    terminal: !!namespace.data && gates("openTerminal").open,
  }
  const router = useRouter()
  const terminal = useOpenTerminal()
  const restart = useRestart(node)
  const [moving, move] = useState<Target>()
  const items = (target: Target) => {
    const { group, select } = target
    const services = target.services.flatMap((s) => current(s) ?? [])
    if (services.length !== target.services.length) return []
    const [one] = services
    if (!one) return []
    const name = project ?? one.namespace
    const access =
      "canChange" in one
        ? {
            change: services.every((s) => "canChange" in s && s.canChange),
            logs: one.canReadLogs,
            terminal: false,
          }
        : rights
    const go = (tab: "logs" | "usage" | "yaml" | "compute") =>
      void router.navigate(serviceLink(name, one, { tab }))
    const run: Record<ActionId, (event: MouseEvent) => void> = {
      logs: () => go("logs"),
      usage: () => go("usage"),
      terminal: () => "pods" in one && terminal.service(name, one),
      limits: () => go("compute"),
      restart: (event) => {
        const { left, top, width, height } = event.currentTarget.getBoundingClientRect()
        const point = event.detail
          ? { x: event.clientX, y: event.clientY }
          : { x: left + width / 2, y: top + height / 2 }
        restart.open({ services, point, restarted: target.restarted })
      },
      move: () => move({ ...target, services }),
      rename: () => move(target),
      yaml: () => go("yaml"),
      tab: () =>
        window.open(router.buildLocation(serviceLink(name, one)).href, "_blank", "noopener"),
      select: () => select?.(),
    }
    return serviceActions(t, services, access, !!select, group).map((action) => ({
      ...action,
      icon: icons[action.id],
      run: run[action.id],
      takesFocus: action.section === "change" && action.id !== "yaml" && action.id !== "limits",
    }))
  }
  return { items, change: rights.change, moving, move, restart }
}

const MenuContext = createContext<{
  current: (s: MenuService) => MenuService | undefined
  show: (opening: Opening) => void
  change: boolean
  items: ReturnType<typeof useActions>["items"]
} | null>(null)

export function ServiceMenus({
  project,
  services,
  node,
  children,
}: {
  project?: string
  services: MenuService[]
  node?: string
  children: ReactNode
}) {
  const [opened, show] = useState<Opening>()
  const collision = collidingNames(services)
  const byKey = new Map(
    services.map((s) => [serviceKey(s), collision(s) ? { ...s, showKind: true } : s]),
  )
  const current = (s: MenuService) => byKey.get(serviceKey(s))
  const { items, change, moving, move, restart } = useActions(current, project, node)
  const actions = opened && items(opened)
  if (opened && !actions?.length) show(undefined)
  const projectServices = services.filter((s): s is Service => "pods" in s)
  const groups = ["view", "change", "open"].map(
    (section) => actions?.filter((a) => a.section === section) ?? [],
  )
  return (
    <MenuContext value={{ show, change, items, current }}>
      {children}
      <PointMenu
        opened={opened && actions?.length ? { ...opened, groups } : undefined}
        onClose={() => show(undefined)}
        focusAfter={() => opened?.focus ?? null}
      />
      {project && moving && change ? (
        <MoveServices
          project={project}
          services={projectServices}
          selected={
            moving.group
              ? projectServices.filter((s) => s.group === moving.group)
              : moving.services.filter((s): s is Service => "pods" in s)
          }
          databases={moving.databases}
          rename={moving.group}
          close={() => move(undefined)}
        />
      ) : null}
      {restart.dialog}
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
          const focus = focusOf(event)
          focus.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "instant" })
          open(focus)
        }
      },
    },
  }
}

export function ServiceMenuButton({
  name,
  onClick,
}: {
  name: string
  onClick: (event: MouseEvent<HTMLButtonElement>) => void
}) {
  const t = useT()
  return (
    <Button
      className="relative"
      variant="ghost"
      size="icon-sm"
      aria-haspopup="menu"
      aria-label={t("notify.more", name)}
      onClick={onClick}
    >
      <DotsIcon aria-hidden="true" />
    </Button>
  )
}
