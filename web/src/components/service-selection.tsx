import { useState, useEffect, type MouseEvent as ReactMouseEvent } from "react"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import XIcon from "~icons/ph/x"
import { editing, rangeOf, toggled } from "@/components/row-selection"
import { useServiceMenus } from "@/components/service-menu"
import { ServiceIcon } from "@/components/service-icon"
import { useT } from "@/i18n"
import { type MenuService as Service, restartable } from "@/model/service-actions"
import { serviceTitle } from "@/model/service"

export function useServiceSelection(services: Service[], matching: Service[], shown = matching) {
  const { change } = useServiceMenus()
  const [{ ids, anchor }, set] = useState<{ ids: string[]; anchor?: string }>({ ids: [] })
  const allowed = (s: Service) => ("canChange" in s ? s.canChange && restartable(s) : change)
  const visible = shown.filter(allowed).map((s) => s.id)
  const selected = new Set(ids)
  const chosen = services.filter((s) => allowed(s) && selected.has(s.id))
  const clear = () => set({ ids: [] })
  const all = () =>
    set({ ids: [...new Set([...ids, ...matching.filter(allowed).map((s) => s.id)])] })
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
    const id = service.id
    const checked = change && selected.has(id)
    const select = change && !checked ? () => toggle(id) : undefined
    const target = { services: checked ? chosen : [service], select }
    const click = (event: ReactMouseEvent) => {
      if (!change || !event.shiftKey || event.metaKey || event.ctrlKey) return
      event.preventDefault()
      toggle(id, true)
    }
    return {
      checked,
      target,
      click,
      icon: (
        <SelectionIcon
          service={service}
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
        hidden={chosen.filter((s) => !visible.includes(s.id)).length}
        all={all}
        clear={clear}
      />
    ) : null,
  }
}

function SelectionIcon({
  service,
  active,
  checked,
  change,
  choose,
}: {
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
          aria-label={serviceTitle(service)}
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
  chosen,
  hidden,
  all,
  clear,
}: {
  chosen: Service[]
  hidden: number
  all: () => void
  clear: () => void
}) {
  const t = useT()
  const { items } = useServiceMenus()
  const actions = items({ services: chosen })
    .filter((a) => a.id === "move" || a.id === "restart")
    .reverse()
  return (
    <div className="sticky bottom-0 z-10 flex flex-wrap items-center gap-2 rounded-xl border bg-card p-2 shadow-sm">
      <span role="status" className="px-1 text-sm font-medium">
        {t("serviceMenu.selected", chosen.length)} {hidden ? t("serviceMenu.hidden", hidden) : null}
      </span>
      <Button size="sm" variant="ghost" onClick={all}>
        {t("files.selectAll")}
      </Button>
      <div className="ml-auto flex flex-wrap items-center gap-2">
        {actions.map((action) => (
          <Button key={action.id} variant="outline" size="sm" onClick={action.run}>
            <action.icon aria-hidden="true" />
            {action.label}
          </Button>
        ))}
        <Button variant="ghost" size="icon-sm" aria-label={t("serviceMenu.clear")} onClick={clear}>
          <XIcon aria-hidden="true" />
        </Button>
      </div>
    </div>
  )
}
