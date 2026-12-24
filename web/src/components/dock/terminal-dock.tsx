import { useEffect, useRef, useState, type RefObject } from "react"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretUpIcon from "~icons/ph/caret-up"
import PlusIcon from "~icons/ph/plus"
import TerminalWindowIcon from "~icons/ph/terminal-window"

import { ControlsSlot } from "@/components/dock/controls"
import { NodeShellTab } from "@/components/dock/node-shell-tab"
import { TerminalPicker } from "@/components/dock/picker"
import { KubectlTab, ShellTab } from "@/components/dock/tabs"
import { useT } from "@/i18n"
import {
  closePicker,
  closeTab,
  dock,
  dockHeight,
  dockMinHeight,
  dockShortcut,
  openPicker,
  PICKER,
  selectTab,
  showDock,
  type DockState,
  type DockTab as Tab,
} from "@/lib/dock"
import { shortPodName } from "@/model/service"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dock,
  DockBar,
  DockHeader,
  DockPanel,
  DockResizer,
  DockTab,
  DockTabList,
  DockTabs,
} from "@zeabur-oss/design-system/components/dock"
import { Kbd } from "@zeabur-oss/design-system/components/kbd"
import { usePresence } from "@zeabur-oss/design-system/components/presence"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

/** Room left above the dock for the page's header. */
const pageRoom = 160

const maxHeight = () => Math.max(dockMinHeight, window.innerHeight - pageRoom)

export function TerminalDock() {
  const t = useT()
  const state = dock.useValue()
  const height = dockHeight.useValue()
  // Mounted closed, so the first opening moves as every later one does.
  const [mounted, setMounted] = useState(false)
  useEffect(() => setMounted(true), [])
  const presence = usePresence<HTMLElement>(state.open && mounted)
  const [max, setMax] = useState(maxHeight)
  const bar = useRef<HTMLButtonElement>(null)
  const section = presence.props.ref

  useEffect(() => {
    const onResize = () => setMax(maxHeight())
    window.addEventListener("resize", onResize)
    return () => window.removeEventListener("resize", onResize)
  }, [])

  useEscape(section)

  useFoldedFocus(state.open, section, bar)

  const shown = Math.min(height, max)

  return (
    <>
      <Dock
        {...presence.props}
        id="dock"
        hidden={!presence.mounted}
        aria-label={t("dock.label")}
        style={{ "--dock-height": `${shown}px` }}
      >
        <DockResizer
          aria-label={t("dock.resize")}
          value={shown}
          min={dockMinHeight}
          max={max}
          onValueChange={dockHeight.set}
        />
        {state.tabs.length === 0 ? (
          <>
            <DockHeader>
              <span className="flex min-w-0 flex-1 items-center gap-1.5 px-1 type-body text-secondary">
                <TerminalWindowIcon aria-hidden="true" className="size-3.5 shrink-0" />
                {t("dock.label")}
              </span>
              <HideDock />
            </DockHeader>
            {presence.mounted ? <TerminalPicker /> : null}
          </>
        ) : (
          <Terminals state={state} mounted={presence.mounted} />
        )}
      </Dock>
      {!state.open && state.tabs.length > 0 ? (
        <DockBar
          ref={bar}
          aria-controls="dock"
          aria-expanded={false}
          aria-keyshortcuts="Control+`"
          onClick={() => showDock(true)}
        >
          <TerminalWindowIcon aria-hidden="true" />
          <span>{t("dock.count", state.tabs.length)}</span>
          <span className="ml-auto flex items-center gap-2">
            <Kbd keys={dockShortcut} className="max-md:hidden" />
            <CaretUpIcon aria-hidden="true" />
          </span>
        </DockBar>
      ) : null}
    </>
  )
}

/** The open terminals as tabs, and the picker as the last one while it is open. */
function Terminals({ state, mounted }: { state: DockState; mounted: boolean }) {
  const t = useT()
  const [controls, setControls] = useState<HTMLElement | null>(null)
  const picked = state.picking && state.active === PICKER
  const active =
    picked || state.tabs.some((tab) => tab.id === state.active) ? state.active : state.tabs[0]?.id
  return (
    <DockTabs value={active} onValueChange={(value) => selectTab(String(value))}>
      <DockHeader>
        <DockTabList aria-label={t("dock.label")} className="flex-initial">
          {state.tabs.map((tab) => (
            <DockTab
              key={tab.id}
              value={tab.id}
              closeLabel={t("dock.close", tabName(tab, t("clusterTools.tab")))}
              onClose={() => closeTab(tab.id)}
            >
              <TerminalWindowIcon aria-hidden="true" />
              <TabLabel tab={tab} />
            </DockTab>
          ))}
          {state.picking ? (
            <DockTab value={PICKER} closeLabel={t("dock.closeNew")} onClose={closePicker}>
              <TerminalWindowIcon aria-hidden="true" />
              {t("dock.new")}
            </DockTab>
          ) : null}
        </DockTabList>
        {state.picking ? null : <NewTerminal />}
        <div ref={setControls} className="ml-auto flex min-w-0 shrink-0 items-center gap-1" />
        <HideDock />
      </DockHeader>
      <ControlsSlot value={controls}>
        {state.tabs.map((tab) => {
          const on = state.open && tab.id === active
          return (
            <DockPanel key={tab.id} value={tab.id}>
              <TabBody tab={tab} shown={on} focus={state.focus} />
            </DockPanel>
          )
        })}
      </ControlsSlot>
      {state.picking ? (
        <DockPanel value={PICKER}>{mounted ? <TerminalPicker autoFocus /> : null}</DockPanel>
      ) : null}
    </DockTabs>
  )
}

function useFoldedFocus(
  open: boolean,
  section: RefObject<HTMLElement | null>,
  bar: RefObject<HTMLButtonElement | null>,
) {
  // Folding it from inside moves the keyboard to the bar, not to the top of the page.
  const wasOpen = useRef(open)
  useEffect(() => {
    if (wasOpen.current && !open && section.current?.contains(document.activeElement))
      bar.current?.focus()
    wasOpen.current = open
  }, [open, section, bar])
}

function useEscape(section: RefObject<HTMLElement | null>) {
  // Escape inside the terminal is the shell's (vi, less); elsewhere in the dock it folds it. A
  // native listener, so an Escape that closes a dialog or a select opened from the dock stays
  // theirs.
  useEffect(() => {
    const element = section.current
    if (!element) return
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return
      if (event.target instanceof Element && event.target.closest(".xterm")) return
      showDock(false)
    }
    element.addEventListener("keydown", onKey)
    return () => element.removeEventListener("keydown", onKey)
  }, [section])
}

function NewTerminal() {
  const t = useT()
  return (
    <Tooltip content={t("dock.new")}>
      <Button variant="muted" size="icon-xs" aria-label={t("dock.new")} onClick={openPicker}>
        <PlusIcon aria-hidden="true" />
      </Button>
    </Tooltip>
  )
}

function HideDock() {
  const t = useT()
  return (
    <Tooltip
      content={
        <span className="flex items-center gap-2">
          {t("dock.hide")}
          <Kbd keys={dockShortcut} />
        </span>
      }
    >
      <Button
        variant="muted"
        size="icon-xs"
        aria-label={t("dock.hide")}
        aria-keyshortcuts="Control+`"
        onClick={() => showDock(false)}
      >
        <CaretDownIcon aria-hidden="true" />
      </Button>
    </Tooltip>
  )
}

function TabBody({ tab, ...rest }: { tab: Tab; shown: boolean; focus: number }) {
  if (tab.kind === "shell") return <ShellTab tab={tab} {...rest} />
  if (tab.kind === "node") return <NodeShellTab tab={tab} {...rest} />
  return <KubectlTab tab={tab} {...rest} />
}

function tabParts(tab: Tab, cluster: string): [string, string | undefined] {
  if (tab.kind === "node") return [tab.node, "root"]
  if (tab.kind === "kubectl") return ["kubectl", tab.project ?? cluster]
  const replica = tab.pod && shortPodName(tab.service, { name: tab.pod })
  return [tab.service.name, [replica, tab.container].filter(Boolean).join(" ")]
}

function tabName(tab: Tab, cluster: string): string {
  if (tab.kind === "node") return `root@${tab.node}`
  return tabParts(tab, cluster).filter(Boolean).join(" ")
}

function TabLabel({ tab }: { tab: Tab }) {
  const t = useT()
  const [main, detail] = tabParts(tab, t("clusterTools.tab"))
  return (
    <span className="flex min-w-0 items-baseline gap-1.5" translate="no">
      <span className="truncate">{main}</span>
      {detail ? (
        <>
          {" "}
          <span className="truncate text-tertiary">{detail}</span>
        </>
      ) : null}
    </span>
  )
}
