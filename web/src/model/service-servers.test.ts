import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import {
  concludes,
  isTaken,
  sameChoice,
  serversChoice,
  serversForm,
  tickAll,
  tickServer,
  toggleLabel,
  type Choice,
} from "@/model/service-servers"

const server = (name: string, more: Partial<Schemas.ServiceServer> = {}) => ({
  name,
  labels: {},
  reserved: false,
  ready: true,
  cordoned: false,
  room: true,
  here: false,
  ...more,
})
const servers = [
  server("vps-1", { room: false }),
  server("vps-2", { labels: { disk: "ssd" } }),
  server("vps-3", { reserved: true, labels: { disk: "ssd", gpu: "true" } }),
]
const now = (more: Partial<Schemas.ServiceServers> = {}): Schemas.ServiceServers => ({
  id: "projects/shop/servers/deployments.apps/web",
  resource: { group: "apps", version: "v1", resource: "deployments" },
  errors: [],
  everywhere: false,
  servers,
  ...more,
})
const all = serversForm({ type: "all", reserved: [] })
const only = (...names: string[]) =>
  serversForm({ type: "servers", servers: names, otherwise: "wait" })

describe("the servers a service may use", () => {
  test("a choice is the same after the form", () => {
    const choices: Choice[] = [
      { type: "all", reserved: ["vps-3"] },
      { type: "servers", servers: ["vps-1", "vps-9"], otherwise: "useAnother" },
      { type: "labels", labels: { disk: "ssd" }, otherwise: "wait" },
    ]
    for (const choice of choices)
      expect(sameChoice(serversChoice(serversForm(choice), servers), choice)).toBe(true)
  })

  test("all servers leave out the reserved one, which one tick adds", () => {
    expect(servers.filter((s) => isTaken(s, all)).map((s) => s.name)).toEqual(["vps-1", "vps-2"])
    const with3 = tickServer(all, servers, "vps-3", true)
    expect(serversChoice(with3, servers)).toEqual({ type: "all", reserved: ["vps-3"] })
  })

  test("ticking the last server names each server and does not choose all servers", () => {
    const without = tickServer(all, servers, "vps-1", false)
    expect(serversChoice(without, servers)).toEqual({
      type: "servers",
      servers: ["vps-2"],
      otherwise: "wait",
    })
    const back = tickServer(without, servers, "vps-1", true)
    expect(serversChoice(back, servers)).toEqual({
      type: "servers",
      servers: ["vps-1", "vps-2"],
      otherwise: "wait",
    })
    expect(serversChoice(tickAll(back, servers, true), servers)).toEqual({
      type: "all",
      reserved: [],
    })
  })

  test("clearing all servers keeps the tick of the reserved one", () => {
    const both = tickServer(all, servers, "vps-3", true)
    expect(tickAll(both, servers, false).ticked).toEqual(["vps-3"])
  })

  test("a label has one value at a time", () => {
    const ssd = toggleLabel(all, "disk", "ssd")
    expect(toggleLabel(ssd, "disk", "hdd").labels).toEqual({ disk: "hdd" })
    expect(toggleLabel(ssd, "disk", "ssd").labels).toEqual({})
  })
})

describe("what a choice leads to", () => {
  test("a choice no server matches, and one with no room, leave a new replica waiting", () => {
    const gone = concludes(now(), only("vps-9"))
    expect(gone).toMatchObject({ type: "unmatched", stuck: true })
    expect(concludes(now(), only("vps-1"))).toMatchObject({ type: "only", stuck: true })
    expect(concludes(now(), only("vps-1", "vps-2"))).toMatchObject({ type: "only", stuck: false })
  })

  test("another server may take what the preferred one cannot, but not a reserved one", () => {
    const prefer = { ...only("vps-1"), otherwise: "useAnother" as const }
    expect(concludes(now(), prefer)).toMatchObject({ type: "prefer", stuck: false })
    const rest = servers.filter((s) => s.name !== "vps-2")
    expect(concludes(now({ servers: rest }), prefer)).toMatchObject({ stuck: true })
  })

  test("the data decides over the choice", () => {
    expect(concludes(now({ dataOn: "vps-1" }), all)).toMatchObject({
      type: "data",
      names: ["vps-1"],
    })
  })
})
