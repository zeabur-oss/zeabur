import { expect, test } from "bun:test"
import type { Schemas } from "@/api/client"
import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { serverRows, sortedRows } from "@/model/node-services"

const service: Schemas.NodeService = {
  workload: { namespace: "shop", group: "apps", kind: "Deployment", name: "web" },
  replicas: 2,
  total: 3,
  nearLimit: false,
  project: true,
  component: false,
  usage: { cpu: "200m", memory: "10Mi", pods: "2" },
}
const part = {
  ...service,
  project: false,
  component: true,
  usage: { cpu: "50m", memory: "5Mi", pods: "2" },
}
const data: Schemas.NodeServices = {
  id: "node",
  items: [service, part, part],
  podScan: "complete",
  errors: [],
  nearLimitPercent: 90,
}
const t = translator(en)
const node = { cpu: "350m", memory: "70Mi" }
const mib = 2 ** 20
test("components and the rest sort with services", () => {
  const rows = serverRows(t, { ...data, nodeUsage: node })
  expect(sortedRows(rows, "memory", true).map((r) => [r.name, r.memory])).toEqual([
    ["System", 50 * mib],
    ["Cluster components", 10 * mib],
    ["web", 10 * mib],
  ])
  expect(sortedRows(rows, "cpu", false).map((r) => [r.name, r.cpu])).toEqual([
    ["System", 50],
    ["Cluster components", 100],
    ["web", 200],
  ])
  expect(sortedRows(rows, "replicas", false)[0]?.name).toBe("web")
})
test("missing samples affect only their column", () => {
  const half = { ...part, usage: { memory: "5Mi", pods: "2" } }
  const rows = serverRows(t, { ...data, items: [half, service], nodeUsage: node })
  expect(rows.at(-1)).toMatchObject({ cpu: undefined, memory: 55 * mib })
  expect(serverRows(t, { ...data, nodeUsage: { cpu: "1m" } }).at(-1)).toMatchObject({
    cpu: undefined,
    memory: undefined,
  })
  expect(serverRows(t, data).at(-1)).toMatchObject({ cpu: undefined, memory: undefined })
})
test("partial lists and partial measurements leave the rest unknown", () => {
  const partial = { ...service, replicas: 3 }
  for (const changed of [
    { items: [partial] },
    { podScan: "partial" as const },
    { items: [{ ...service, usage: undefined }] },
  ]) {
    const rows = serverRows(t, { ...data, ...changed, nodeUsage: node })
    expect(rows.at(-1)).toMatchObject({ cpu: undefined, memory: undefined })
    expect(rows[0]?.name).toBe("web")
  }
})
test("a service outside projects has a row of its own and isn't counted as System", () => {
  const outside = { ...service, project: false, workload: { ...service.workload, name: "agent" } }
  const rows = serverRows(t, { ...data, items: [service, outside, part], nodeUsage: node })
  expect(rows.map((r) => r.name)).toEqual(["web", "agent", "Cluster components", "System"])
  expect(rows.at(-1)).toMatchObject({ memory: 45 * mib })
})
test("workloads of two API groups with one kind and name have rows of their own", () => {
  const other = { ...service, workload: { ...service.workload, group: "apps.kruise.io" } }
  const [first, second] = serverRows(t, { ...data, items: [service, other] })
  expect([first?.name, second?.name]).toEqual([
    "web (Deployment.apps)",
    "web (Deployment.apps.kruise.io)",
  ])
  expect(first?.key).not.toBe(second?.key)
})
