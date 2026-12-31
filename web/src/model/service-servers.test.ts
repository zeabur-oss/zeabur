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
  here: false,
  ...more,
})
const servers = [
  server("vps-1"),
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
  test("a choice that no server matches says so", () => {
    expect(concludes(now(), only("vps-9"))).toEqual({ type: "unmatched", names: [] })
  })

  test("a choice without the server that has the data matches no server", () => {
    const data = now({ dataOn: "vps-1" })
    expect(concludes(data, only("vps-2"))).toMatchObject({ type: "unmatched", apart: "vps-1" })
    const reserved = now({ dataOn: "vps-3" })
    expect(concludes(reserved, all)).toMatchObject({ type: "unmatched", apart: "vps-3" })
    expect(concludes({ ...reserved, everywhere: true }, all).type).toBe("data")
  })

  test("a choice that may use another server uses the one that has the data", () => {
    const prefer = { ...only("vps-2"), otherwise: "useAnother" as const }
    expect(concludes(now({ dataOn: "vps-1" }), prefer)).toEqual({ type: "data", names: ["vps-1"] })
    expect(concludes(now({ dataOn: "vps-3" }), prefer).type).toBe("unmatched")
  })

  test("no server matches when the one with the data left the cluster", () => {
    const gone = now({ dataOn: "vps-9" })
    for (const form of [all, only("vps-2"), only("vps-9")])
      expect(concludes(gone, form)).toMatchObject({ type: "unmatched", apart: "vps-9" })
  })

  test("the data decides over the choice", () => {
    expect(concludes(now({ dataOn: "vps-1" }), all)).toMatchObject({
      type: "data",
      names: ["vps-1"],
    })
  })
})
