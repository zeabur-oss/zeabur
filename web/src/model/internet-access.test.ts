import { expect, test } from "bun:test"

import type { Endpoint } from "@/model/service"

import {
  formOf,
  openChange,
  openedOf,
  outsideOf,
  problemsOf,
  type Opening,
} from "@/model/internet-access"

const inside = { host: "pg-rw.shop.svc", port: 5432 }
const root = { group: "postgresql.cnpg.io", version: "v1", resource: "clusters", name: "pg" }
const opening: Opening = { type: "offered", service: "pg-rw", port: 5432, encrypted: true }

const origin = { kind: "Service", name: "pg-rw-public-5432" }

const opened = (
  addresses: Endpoint["ports"][number]["addresses"],
  over: Partial<Endpoint["ports"][number]> = {},
  ranges?: string[],
): Endpoint => ({
  name: "pg-rw-public-5432",
  type: "LoadBalancer",
  ports: [{ port: 15432, protocol: "TCP", origin, addresses, ...over }],
  opens: {
    service: "pg-rw",
    port: 5432,
    ...(ranges ? { sources: { ranges, enforced: true } } : {}),
  },
  provenance: {},
  origin,
})

test("clients use the load balancer's addresses, or the servers' while it has none", () => {
  const node = { kind: "node", address: "198.51.100.5:31017" } as const
  const balancer = { kind: "loadBalancer", address: "[2001:db8::7]:15432" } as const
  expect(outsideOf(opened([node, balancer], { nodePort: 31017 }))).toEqual({
    addresses: [{ host: "[2001:db8::7]", port: 15432 }],
    port: 15432,
  })
  expect(outsideOf(opened([node], { nodePort: 31017 }))).toEqual({
    addresses: [{ host: "198.51.100.5", port: 31017 }],
    port: 31017,
    waiting: { nodePort: 31017 },
  })
  expect(outsideOf(opened([])).waiting).toEqual({ nodePort: undefined })
})

test("an open port fills the form it is changed with", () => {
  const e = opened([], {}, ["198.51.100.7/32", "2001:db8::/32"])
  expect(openedOf([e], inside)).toBe(e)
  expect(openedOf([e], { ...inside, port: 5433 })).toBeUndefined()
  expect(formOf(inside, e)).toEqual({
    external: "15432",
    ranges: "198.51.100.7\n2001:db8::/32",
  })
  expect(formOf(inside, undefined)).toEqual({ external: "5432", ranges: "" })
})

test("the change names the port only when it is another one, and the addresses only when some are", () => {
  const change = { op: "publicPort", service: "pg-rw", port: 5432 } as const
  expect(openChange(root, opening, { external: "5432", ranges: " " })).toEqual({
    ...change,
    root: {
      name: "pg",
      resource: { group: "postgresql.cnpg.io", version: "v1", resource: "clusters" },
    },
  })
  expect(
    openChange(root, opening, { external: "15432", ranges: "198.51.100.7\n203.0.113.0/24" }),
  ).toMatchObject({ external: 15432, sourceRanges: ["198.51.100.7", "203.0.113.0/24"] })
})

test("a port out of range and an entry that is no address are wrong", () => {
  expect(problemsOf({ external: "70000", ranges: "" }).external).toBe(true)
  expect(problemsOf({ external: "", ranges: "" }).external).toBe(true)
  expect(problemsOf({ external: "5432", ranges: "office\n198.51.100.7" })).toEqual({
    external: false,
    ranges: ["office"],
  })
})
