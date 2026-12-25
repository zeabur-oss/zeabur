import { beforeEach, describe, expect, test } from "bun:test"

import {
  clearInput,
  closePicker,
  closeTab,
  dock,
  isDockShortcut,
  openClusterKubectl,
  openDatabaseShell,
  openKubectl,
  openNodeShell,
  openPicker,
  openShell,
  openShellIn,
  PICKER,
  setNodeShellPod,
  updateShell,
} from "@/lib/dock"

describe("the dock", () => {
  beforeEach(() => dock.set({ open: false, tabs: [], focus: 0 }))

  test("Ctrl+` toggles; a backtick alone, or with another modifier, types", () => {
    const key = (over: Partial<KeyboardEvent>) => ({
      ctrlKey: false,
      metaKey: false,
      altKey: false,
      shiftKey: false,
      code: "Backquote",
      key: "`",
      ...over,
    })
    expect(isDockShortcut(key({ ctrlKey: true }))).toBe(true)
    // A layout that prints ^ on that key.
    expect(isDockShortcut(key({ ctrlKey: true, key: "^" }))).toBe(true)
    expect(isDockShortcut(key({}))).toBe(false)
    expect(isDockShortcut(key({ ctrlKey: true, shiftKey: true, key: "~" }))).toBe(false)
    expect(isDockShortcut(key({ metaKey: true }))).toBe(false)
    expect(isDockShortcut(key({ ctrlKey: true, altKey: true }))).toBe(false)
  })

  const api = { kind: "Deployment", name: "api" }
  const pods = () => dock.get().tabs.map((tab) => ("pod" in tab ? tab.pod : undefined))
  const shown = () => dock.get().tabs.find((tab) => tab.id === dock.get().active)

  test("a replica's terminal opens once; asking again shows it", () => {
    openShell("shop", api, "api-1")
    openKubectl("shop")
    openShell("shop", api, "api-1")
    expect(dock.get().open).toBe(true)
    expect(pods()).toStrictEqual(["api-1", undefined])
    expect(shown()).toMatchObject({ kind: "shell", pod: "api-1" })
  })

  test("another replica of the service gets a terminal of its own", () => {
    openShell("shop", api, "api-1")
    openShell("shop", api, "api-2")
    expect(pods()).toStrictEqual(["api-1", "api-2"])
    expect(shown()).toMatchObject({ pod: "api-2" })
  })

  test("a folder opens in the replica's terminal, whatever its name holds", () => {
    openShell("shop", api, "api-1")
    openShellIn("shop", api, { pod: "api-1", container: "api" }, "/srv/it's here")
    expect(pods()).toStrictEqual(["api-1"])
    expect(shown()).toMatchObject({ input: "\u0015cd -- '/srv/it'\\''s here'\r" })
    openShellIn("shop", api, { pod: "api-2", container: "api" }, "/srv")
    expect(pods()).toStrictEqual(["api-1", "api-2"])
    const id = dock.get().active ?? ""
    clearInput(id)
    expect(shown()).toMatchObject({ input: undefined })
  })

  test("a replica left for another in its tab can be opened again", () => {
    openShell("shop", api, "api-1")
    updateShell(dock.get().tabs[0]?.id ?? "", { pod: "api-2" })
    openShell("shop", api, "api-1")
    expect(pods()).toStrictEqual(["api-2", "api-1"])
    expect(new Set(dock.get().tabs.map((tab) => tab.id)).size).toBe(2)
  })

  test("asking for the service alone shows the terminal it has", () => {
    openShell("shop", api, "api-1")
    openShell("shop", api)
    expect(pods()).toStrictEqual(["api-1"])
  })

  test("the picker gives way to the terminal chosen in it", () => {
    openShell("shop", api, "api-1")
    openPicker()
    expect(dock.get()).toMatchObject({ picking: true, active: PICKER })
    openShell("shop", api, "api-2")
    expect(dock.get().picking).toBeFalsy()
    expect(shown()).toMatchObject({ pod: "api-2" })
  })

  test("closing the picker shows a terminal again", () => {
    openShell("shop", api, "api-1")
    openPicker()
    closePicker()
    expect(dock.get().picking).toBe(false)
    expect(shown()).toMatchObject({ pod: "api-1" })
  })

  test("a database's terminal is a shell tab that names the database", () => {
    const orders = { engine: "postgresql", kind: "Cluster", name: "orders" }
    openDatabaseShell("shop", orders)
    openDatabaseShell("shop", orders, "orders-2")
    expect(dock.get().tabs).toMatchObject([
      {
        kind: "shell",
        project: "shop",
        service: { kind: "Cluster", name: "orders" },
        pod: "orders-2",
        database: { engine: "postgresql", name: "orders" },
      },
    ])
  })

  test("the cluster's kubectl terminal is a tab of its own, beside a project's", () => {
    openKubectl("shop")
    openClusterKubectl()
    openClusterKubectl()
    const state = dock.get()
    expect(state.tabs.map((tab) => tab.id)).toStrictEqual(["kubectl:shop", "kubectl@cluster"])
    expect(state.tabs[1]).toMatchObject({ kind: "kubectl", asked: 2 })
    expect(state.tabs[1]).not.toHaveProperty("project", expect.anything())
    expect(state.active).toBe("kubectl@cluster")
  })

  test("a command replaces the line being typed, and runs only when asked", () => {
    openClusterKubectl({ command: "kubectl drain vps-3" })
    expect(dock.get().tabs[0]).toMatchObject({ asked: 1, input: "\u0015kubectl drain vps-3" })
    openClusterKubectl({ command: "kubectl drain vps-3 --force", run: true })
    expect(dock.get().tabs[0]).toMatchObject({
      asked: 2,
      input: "\u0015kubectl drain vps-3 --force\r",
    })
    openClusterKubectl()
    expect(dock.get().tabs[0]).toMatchObject({ asked: 3, input: undefined })
  })

  test("a command is typed once: after the terminal has it, a new session gets nothing", () => {
    openClusterKubectl({ command: "kubectl drain vps-3", run: true })
    clearInput("kubectl@cluster")
    expect(dock.get().tabs[0]).toMatchObject({ input: undefined })
    openClusterKubectl({ command: "kubectl drain vps-3", run: true })
    expect(dock.get().tabs[0]).toMatchObject({ input: "\u0015kubectl drain vps-3\r" })
  })

  test("a server has one terminal: asking again shows it, and lets it start anew", () => {
    openNodeShell("vps-1")
    const id = dock.get().active ?? ""
    setNodeShellPod(id, "shell-1")
    openNodeShell("vps-2")
    openNodeShell("vps-1")
    expect(shown()).toMatchObject({ id, node: "vps-1", pod: "shell-1", asked: 2 })
  })

  test("a terminal left on a server opens in a tab that starts none", () => {
    openNodeShell("vps-1", "shell-1")
    openNodeShell("vps-1", "shell-1")
    expect(dock.get().tabs).toMatchObject([{ node: "vps-1", pod: "shell-1", asked: 0 }])
  })

  test("closing shows the tab beside it and leaves the dock open after the last", () => {
    openShell("shop", api)
    openShell("shop", { kind: "Deployment", name: "worker" })
    openKubectl("shop")
    const [first, second] = dock.get().tabs.map((tab) => tab.id)
    closeTab("kubectl:shop")
    expect(dock.get().active).toBe(second)
    closeTab(first ?? "")
    expect(dock.get().active).toBe(second)
    closeTab(second ?? "")
    expect(dock.get()).toMatchObject({ open: true, tabs: [], active: undefined })
  })
})
