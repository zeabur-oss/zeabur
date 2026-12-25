// The terminals docked under every page: which are open and which is shown. Kept here, outside the
// pages, so a terminal lives on while the person moves between pages and services.
import * as z from "zod/mini"

import { persisted, store } from "@/lib/stores"
import { databaseKind } from "@/lib/place"

export interface ServiceRef {
  kind: string
  name: string
}

export interface DatabaseRef {
  /** `databaseKind`: the engine, or the provider of a database Zeabur did not create. */
  engine: string
  name: string
}

export type DockTab =
  | {
      id: string
      kind: "kubectl"
      /** The project it acts in; the whole cluster when absent. */
      project?: string
      /** Bumped by each explicit ask, which attaches or plans a tools pod without another click. */
      asked: number
      /** The tools pod the last ask named. */
      pod?: string
      /** Typed into the terminal for the last ask, in place of the line being typed. */
      input?: string
    }
  | {
      id: string
      kind: "shell"
      project: string
      service: ServiceRef
      pod?: string
      /** Named in the tab when the replica has more than one. */
      container?: string
      /** A database's members instead of a service's replicas: `service` is its object. */
      database?: DatabaseRef
      /** Typed into the terminal once it is open, in place of the line being typed. */
      input?: string
    }
  | {
      id: string
      kind: "node"
      node: string
      /** Bumped by each explicit ask, which starts a terminal when the tab has none open. */
      asked: number
      /** The shell pod, which only lives as long as its terminal; absent until one is started. */
      pod?: string
    }

export interface DockState {
  open: boolean
  tabs: DockTab[]
  active?: string
  /** The picker is open beside the terminals, as the tab `PICKER`. */
  picking?: boolean
  /** Bumped when the shown terminal should take the keyboard. */
  focus: number
}

export const PICKER = "new"

export const dock = store<DockState>({ open: false, tabs: [], focus: 0 })

export const dockMinHeight = 160
export const dockHeight = persisted(
  "zeabur.dock.height",
  z.number().check(z.gte(dockMinHeight)),
  320,
)

const update = (patch: Partial<DockState>) => dock.set({ ...dock.get(), ...patch })

export function showDock(open: boolean) {
  const state = dock.get()
  update({ open, focus: open ? state.focus + 1 : state.focus })
}

export const toggleDock = () => showDock(!dock.get().open)

export function selectTab(id: string) {
  update({ active: id, open: true, focus: dock.get().focus + 1 })
}

/** Opens the list of what a terminal can open in, beside the ones open. */
export const openPicker = () => update({ picking: true, active: PICKER, open: true })

export function closePicker() {
  const { tabs, active, focus } = dock.get()
  update({
    picking: false,
    active: active === PICKER ? tabs.at(-1)?.id : active,
    focus: focus + 1,
  })
}

let opened = 0

/** Opens a terminal in the replica, or shows the one already open there; without a replica, in the
 * service. */
export function openShell(
  project: string,
  service: ServiceRef,
  pod?: string,
  database?: DatabaseRef,
) {
  const state = dock.get()
  const found = state.tabs.find(
    (tab) =>
      tab.kind === "shell" &&
      tab.project === project &&
      tab.service.kind === service.kind &&
      tab.service.name === service.name &&
      // A tab that names no replica yet takes the one asked for.
      (!pod || !tab.pod || tab.pod === pod),
  )
  // Not named by its replica, which the person can change in the tab.
  const id = found?.id ?? `shell:${++opened}`
  const tabs = found
    ? state.tabs.map((tab) => (tab === found && pod ? { ...tab, pod } : tab))
    : [...state.tabs, { id, kind: "shell" as const, project, service, pod, database }]
  dock.set({ tabs, active: id, open: true, focus: state.focus + 1 })
}

/** Opens a terminal in a folder of a replica's container, or takes the one already open there to
 * it. */
export function openShellIn(
  project: string,
  service: ServiceRef,
  { pod, container }: { pod: string; container: string },
  folder: string,
) {
  const state = dock.get()
  const input = typed(`cd -- '${folder.replaceAll("'", `'\\''`)}'`, true)
  const found = state.tabs.find(
    (tab) =>
      tab.kind === "shell" &&
      tab.project === project &&
      tab.service.kind === service.kind &&
      tab.service.name === service.name &&
      tab.pod === pod &&
      (tab.container ?? container) === container,
  )
  const id = found?.id ?? `shell:${++opened}`
  const tabs = found
    ? state.tabs.map((tab) => (tab.id === id && tab.kind === "shell" ? { ...tab, input } : tab))
    : [...state.tabs, { id, kind: "shell" as const, project, service, pod, container, input }]
  dock.set({ tabs, active: id, open: true, focus: state.focus + 1 })
}

/** Opens a terminal in the database's server, or shows the one already open. */
export const openDatabaseShell = (
  project: string,
  database: DatabaseRef & { kind: string; provider?: string; unmanaged?: boolean },
  pod?: string,
) =>
  openShell(project, { kind: database.kind, name: database.name }, pod, {
    engine: databaseKind(database),
    name: database.name,
  })

/** Opens the project's kubectl terminal, or shows it. Each ask attaches to the tools pod named, or a
 * running one, or plans one. */
export const openKubectl = (project: string, options?: KubectlOptions) =>
  openTools(project, options)

/** Opens the kubectl terminal for the whole cluster, as `openKubectl` does a project's. */
export const openClusterKubectl = (options?: KubectlOptions) => openTools(undefined, options)

interface KubectlOptions {
  pod?: string
  /** Typed into the terminal once it is open, in place of the line being typed. */
  command?: string
  /** Runs `command` at once; otherwise the person reads it and presses Enter. */
  run?: boolean
}

/** Ctrl+U first: the shell drops what is typed before the cursor, so the command never joins a
 * half-typed one. */
const typed = (command: string | undefined, run = false) =>
  command === undefined ? undefined : `\u0015${command}${run ? "\r" : ""}`

/** `@` is in no namespace's name, so the cluster's never meets a project's. */
const kubectlId = (project: string | undefined) =>
  project === undefined ? "kubectl@cluster" : `kubectl:${project}`

function openTools(project: string | undefined, { pod, command, run }: KubectlOptions = {}) {
  const state = dock.get()
  const input = typed(command, run)
  const id = kubectlId(project)
  const found = state.tabs.find((tab) => tab.id === id)
  const tabs = found
    ? state.tabs.map((tab) =>
        tab.id === id && tab.kind === "kubectl"
          ? { ...tab, asked: tab.asked + 1, pod, input }
          : tab,
      )
    : [...state.tabs, { id, kind: "kubectl" as const, project, asked: 1, pod, input }]
  dock.set({ tabs, active: id, open: true, focus: state.focus + 1 })
}

/** Shows the node's root shell, or starts one; with `pod`, the shell in that pod. */
export function openNodeShell(node: string, pod?: string) {
  const state = dock.get()
  const found = state.tabs.find(
    (tab) => tab.kind === "node" && tab.node === node && (!pod || tab.pod === pod),
  )
  const id = found?.id ?? `node:${++opened}`
  const tabs = found
    ? state.tabs.map((tab) =>
        tab === found && tab.kind === "node" && !pod ? { ...tab, asked: tab.asked + 1 } : tab,
      )
    : [...state.tabs, { id, kind: "node" as const, node, pod, asked: pod ? 0 : 1 }]
  dock.set({ tabs, active: id, open: true, focus: state.focus + 1 })
}

/** The pod the node's terminal runs in, once it is started. */
export function setNodeShellPod(id: string, pod: string) {
  update({
    tabs: dock
      .get()
      .tabs.map((tab) => (tab.id === id && tab.kind === "node" ? { ...tab, pod } : tab)),
  })
}

export function updateShell(id: string, patch: { pod?: string; container?: string }) {
  const state = dock.get()
  update({
    tabs: state.tabs.map((tab) =>
      tab.id === id && tab.kind === "shell" ? { ...tab, ...patch } : tab,
    ),
  })
}

/** Clears a tab's input once the terminal has it, so a new session does not type it again. */
export function clearInput(id: string) {
  const state = dock.get()
  update({
    tabs: state.tabs.map((tab) =>
      tab.id === id && tab.kind !== "node" ? { ...tab, input: undefined } : tab,
    ),
  })
}

/** The tab beside it is shown next; the dock stays open, empty, after the last. */
export function closeTab(id: string) {
  const state = dock.get()
  const index = state.tabs.findIndex((tab) => tab.id === id)
  if (index < 0) return
  const tabs = state.tabs.filter((tab) => tab.id !== id)
  const active =
    state.active === id ? (tabs[Math.min(index, tabs.length - 1)]?.id ?? undefined) : state.active
  dock.set({ ...state, tabs, active, focus: state.focus + 1 })
}

const mac = typeof navigator !== "undefined" && /Mac|iPhone|iPad|iPod/.test(navigator.platform)

/** As the keys show it. */
export const dockShortcut = mac ? "⌃`" : "Ctrl `"

/** Ctrl+` (VS Code's): on the key left of 1 whatever the layout prints there, so a plain backtick
 * still types. */
export function isDockShortcut(
  event: Pick<KeyboardEvent, "ctrlKey" | "metaKey" | "altKey" | "shiftKey" | "code" | "key">,
): boolean {
  return (
    event.ctrlKey &&
    !event.metaKey &&
    !event.altKey &&
    !event.shiftKey &&
    (event.code === "Backquote" || event.key === "`")
  )
}
