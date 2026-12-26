import { expect, test } from "bun:test"
import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { serviceActions } from "@/model/service-actions"
import { service, pod } from "@/test/fixtures"

const t = translator(en)
const web = service({ pods: [pod()] })
const task = service({ kind: "CronJob" })
const rights = { logs: true, change: true, terminal: true }

test("jobs can move but have no restart or terminal", () => {
  const ids = serviceActions(t, [task], rights, true).map((a) => a.id)
  expect(ids).toContain("move")
  expect(ids).not.toContain("restart")
  expect(ids).not.toContain("terminal")
  for (const kind of ["Job", "CronJob"] as const)
    expect(serviceActions(t, [service({ kind })], rights, true).map((a) => a.id)).not.toContain(
      "usage",
    )
})
test("a viewer sees only available actions", () => {
  const actions = serviceActions(t, [web], { logs: false, change: false, terminal: false }, true)
  const item = (id: string) => actions.find((a) => a.id === id)
  expect(serviceActions(t, [web], { ...rights, change: false }, false, "shop")).toEqual([])
  expect(item("restart")).toBeUndefined()
  expect(item("terminal")).toBeUndefined()
  expect(item("move")).toBeUndefined()
  expect(item("yaml")).toBeUndefined()
  expect(item("usage")).toBeDefined()
  expect(item("logs")).toBeUndefined()
  expect(item("select")).toBeUndefined()
})
test("selection belongs to the table and a group has its own actions", () => {
  const ids = (table: boolean, group?: string) =>
    serviceActions(t, [web], rights, table, group).map((a) => a.id)
  expect(ids(true)).toContain("select")
  expect(ids(false)).not.toContain("select")
  expect(ids(false, "shop")).toEqual(["restart", "rename"])
  expect(ids(false, "")).not.toContain("rename")
  expect(serviceActions(t, [task, web], rights, true).map((a) => a.id)).toEqual(["restart", "move"])
})
