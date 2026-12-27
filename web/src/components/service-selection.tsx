import { useState, useEffect, type MouseEvent as ReactMouseEvent } from "react"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import XIcon from "~icons/ph/x"
import { editing, rangeOf, toggled } from "@/components/row-selection"
import { useServiceMenus } from "@/components/service-menu"
import { ServiceIcon } from "@/components/service-icon"
import { useT } from "@/i18n"
import {
  type MenuService as Service,
  restartable,
  serviceKey,
  menuName,
} from "@/model/service-actions"
import { serviceTitle } from "@/model/service"

export function useServiceSelection(services: Service[], matching: Service[], shown = matching) {
  const { change, current } = useServiceMenus()
  const [{ ids, anchor }, set] = useState<{ ids: string[]; anchor?: string }>({ ids: [] })
  const allowed = (s: Service) => ("canChange" in s ? s.canChange && restartable(s) : change)
  const live = new Set(services.filter(allowed).map(serviceKey))
  if (ids.some((id) => !live.has(id)) || (anchor && !live.has(anchor)))
    set(retained(ids, anchor, (id) => live.has(id)))
  const restarted = (done: Service[]) => {
    const removed = new Set(done.map(serviceKey))
    set(({ ids, anchor }) => retained(ids, anchor, (id) => !removed.has(id)))
  }
  const visible = shown.filter(allowed).map(serviceKey)
  const selected = new Set(ids)
  const chosen = services.filter((s) => allowed(s) && selected.has(serviceKey(s)))
  const clear = () => set({ ids: [] })
  const all = () =>
    set({ ids: [...new Set([...ids, ...matching.filter(allowed).map(serviceKey)])] })
  const toggle = (id: string, shift = false) => {
    if (shift && anchor && visible.includes(anchor)) {
      set({ ids: [...new Set([...ids, ...rangeOf(visible, anchor, id)])], anchor })
    } else set({ ids: toggled(ids, id), anchor: id })
  }
  const active = chosen.length > 0
  useEffect(() => {
    if (!active) return
    const escape = (e: KeyboardEvent) => {
      if (
        e.key === "Escape" &&
        !e.defaultPrevented &&
        !e.isComposing &&
        e.target &&
        !editing(e.target)
      )
        clear()
    }
    window.addEventListener("keydown", escape)
    return () => window.removeEventListener("keydown", escape)
  }, [active])
  const row = (service: Service) => {
    const change = allowed(service)
    const id = serviceKey(service)
    const item = current(service) ?? service
    const name = menuName(item, serviceTitle(item))
    const control = item.showKind && "canChange" in item ? item.namespace + "/" + name : name
    const checked = change && selected.has(id)
    const select = change && !checked ? () => toggle(id) : undefined
    const target = { services: checked ? chosen : [service], select, restarted }
    const click = (event: ReactMouseEvent) => {
      if (!change || !event.shiftKey || event.metaKey || event.ctrlKey) return
      event.preventDefault()
      toggle(id, true)
    }
    return {
      checked,
      name,
      control,
      target,
      click,
      icon: (
        <SelectionIcon
          service={service}
          label={control}
          active={active}
          checked={checked}
          change={change}
          choose={(shift) => toggle(id, shift)}
        />
      ),
    }
  }
  return {
    row,
    keys: (e: React.KeyboardEvent) => {
      if (
        visible.length &&
        !editing(e.target) &&
        (e.metaKey || e.ctrlKey) &&
        e.key.toLowerCase() === "a"
      ) {
        e.preventDefault()
        all()
      }
    },
    bar: active ? (
      <SelectionBar
        chosen={chosen}
        restarted={restarted}
        hidden={chosen.filter((s) => !visible.includes(serviceKey(s))).length}
        all={all}
        clear={clear}
      />
    ) : null,
  }
}

function retained(ids: string[], anchor: string | undefined, keep: (id: string) => boolean) {
  return { ids: ids.filter(keep), anchor: anchor && keep(anchor) ? anchor : undefined }
}

function SelectionIcon({
  label,
  service,
  active,
  checked,
  change,
  choose,
}: {
  label: string
  service: Service
  active: boolean
  checked: boolean
  change: boolean
  choose: (shift: boolean) => void
}) {
  const icon = <ServiceIcon service={service} size="sm" />
  if (!change) return <span className="grid size-5 shrink-0 place-items-center">{icon}</span>
  return (
    <span className="relative z-1 grid size-5 shrink-0 place-items-center">
      <span
        className={
          active
            ? undefined
            : "opacity-0 focus-within:opacity-100 group-hover/row:opacity-100 group-focus-within/row:opacity-100 pointer-coarse:opacity-100"
        }
      >
        <Checkbox
          aria-label={label}
          checked={checked}
          onCheckedChange={(_, details) =>
            choose(details.event instanceof MouseEvent && details.event.shiftKey)
          }
        />
      </span>
      {!active ? (
        <span className="pointer-events-none absolute group-hover/row:hidden group-focus-within/row:hidden pointer-coarse:hidden">
          {icon}
        </span>
      ) : null}
    </span>
  )
}

function SelectionBar({
  restarted,
  chosen,
  hidden,
  all,
  clear,
}: {
  restarted: (done: Service[]) => void
  chosen: Service[]
  hidden: number
  all: () => void
  clear: () => void
}) {
  const t = useT()
  const { items } = useServiceMenus()
  const actions = items({ services: chosen, restarted })
    .filter((a) => a.id === "move" || a.id === "restart")
    .reverse()
  return (
    <div className="sticky bottom-0 z-10">
      <Card
        footer={
          <>
            <span role="status" className="px-1 text-sm font-medium">
              {t("serviceMenu.selected", chosen.length)}{" "}
              {hidden ? t("serviceMenu.hidden", hidden) : null}
            </span>
            <Button variant="ghost" onClick={all}>
              {t("files.selectAll")}
            </Button>
            <div className="ml-auto flex flex-wrap items-center gap-2">
              {actions.map((action) => (
                <Button key={action.id} variant="secondary" onClick={action.run}>
                  <action.icon aria-hidden="true" />
                  {action.label}
                </Button>
              ))}
              <Button variant="ghost" icon aria-label={t("serviceMenu.clear")} onClick={clear}>
                <XIcon aria-hidden="true" />
              </Button>
            </div>
          </>
        }
      />
    </div>
  )
}
