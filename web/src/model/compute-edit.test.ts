import { expect, test } from "bun:test"

import {
  amountProblem,
  computeChanges,
  computeOf,
  computeValid,
  replicasProblem,
} from "@/model/compute-edit"
import type { Service } from "@/model/service"

const workload = { kind: "Deployment", name: "web" } as const
const origin = {
  apiVersion: "apps/v1",
  kind: "Deployment",
  name: "web",
  namespace: "shop",
  fieldPath: "",
}
const container = (name: string, more: Partial<Service["containers"][0]> = {}) => ({
  name,
  origin,
  mounts: [],
  env: [],
  importedEnv: [],
  ...more,
})
const service: Pick<Service, "kind" | "replicas" | "containers"> = {
  kind: "Deployment",
  replicas: { desired: 2, ready: 2 },
  containers: [
    container("setup", { init: true }),
    container("web", { resources: { requests: { cpu: "100m" }, limits: { memory: "256Mi" } } }),
    container("proxy"),
  ],
}

test("only the count and the amounts that were edited are sent, an emptied one to remove it", () => {
  const before = computeOf(service)
  const [web, proxy] = before.containers
  if (!web || !proxy) throw new Error("two containers run")
  expect(computeChanges(workload, before, before)).toEqual([])
  expect(
    computeChanges(workload, before, {
      replicas: "3",
      containers: [{ ...web, cpuRequest: "", memoryLimit: " 512Mi " }, proxy],
    }),
  ).toEqual([
    { op: "scale", workload, replicas: 3 },
    {
      op: "resources",
      workload,
      container: "web",
      requests: { cpu: null },
      limits: { memory: "512Mi" },
    },
  ])
})

test("a kind that runs on every node has no count", () => {
  const before = computeOf({ ...service, kind: "DaemonSet" })
  expect(before.replicas).toBeUndefined()
  expect(computeValid(before)).toBe(true)
})

test("counts that are not whole numbers up to 1000 are refused", () => {
  expect(["0", "1000"].map(replicasProblem)).toEqual([undefined, undefined])
  expect(["", "-1", "1.5", "1001"].map(replicasProblem)).toEqual(Array(4).fill("replicas"))
})

test("a reservation above its limit and an amount without a unit it knows are refused", () => {
  const typed = { cpuRequest: "2", memoryRequest: "1Gi", cpuLimit: "1", memoryLimit: "2Gi" }
  expect(amountProblem(typed, "cpuRequest")).toBe("aboveLimit")
  expect(amountProblem(typed, "memoryRequest")).toBeUndefined()
  expect(amountProblem({ ...typed, memoryLimit: "lots" }, "memoryLimit")).toBe("quantity")
})

test("a typed memory limit can reach the project maximum but cannot exceed it", () => {
  const values = computeOf(service)
  const maximum = 256 * 2 ** 20
  expect(computeValid(values, maximum)).toBe(true)
  expect(computeValid(values, maximum - 1)).toBe(false)
  expect(computeValid(values)).toBe(true)
  expect(computeValid({ ...values, replicas: "3" }, maximum - 1, values)).toBe(true)
})
