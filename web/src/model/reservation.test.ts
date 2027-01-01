import { describe, expect, it, test } from "bun:test"

import type { Schemas } from "@/api/client"
import {
  add,
  addable,
  buildsWait,
  isChanged,
  isTicked,
  labelChange,
  labelProblem,
  labelsElsewhere,
  listed,
  nextReservation,
  otherArchitectures,
  reservationForm,
  reservationRequest,
  stayingHere,
  tick,
  allowAll,
  validKey,
} from "@/model/reservation"

const service = (
  name: string,
  state: Partial<Schemas.ReservationService> = {},
): Schemas.ReservationService => ({
  workload: { namespace: "shop", group: "apps", kind: "Deployment", name },
  here: false,
  allowed: false,
  ...state,
})

const helm = { type: "tool", tool: "Helm" } as const

const names = (services: Schemas.ReservationService[]) => services.map((s) => s.workload.name)

test("a service and a workload of another API group with its name are ticked apart", () => {
  const web = service("web")
  const other = { ...web, workload: { ...web.workload, group: "apps.kruise.io" } }
  const form = tick(reservationForm(true, [web, other]), web.workload, true)
  expect([web, other].map((s) => isTicked(s, form))).toEqual([true, false])
})

describe("a server for builds", () => {
  it("lists the services that still run there", () => {
    const services = [
      service("api", { here: true }),
      service("agent", { here: true, fixed: { type: "everywhere" } }),
      service("elsewhere"),
    ]
    expect(stayingHere(services).map((s) => s.name)).toEqual(["api"])
  })

  it("names the processors its images don't run on", () => {
    const [own, same, other] = [
      { name: "vps-1", architecture: "arm64" },
      { name: "vps-2", architecture: "arm64" },
      { name: "vps-3", architecture: "amd64" },
    ] as const
    expect(otherArchitectures(own, [own, same, other])).toEqual(["amd64"])
    expect(otherArchitectures(own, [own, same])).toEqual([])
  })

  it("can be asked for the same choice again only while Zeabur Builder does not follow it", () => {
    const again = (who: "all" | "builds", only: boolean, servers: string[]) =>
      nextReservation({
        who,
        now: who,
        builds: { only, servers },
        services: [],
        form: undefined,
      })
    expect(again("all", false, [])).toBeUndefined()
    expect(again("all", true, [])).toEqual({ type: "all" })
    expect(again("builds", true, ["vps-3"])).toBeUndefined()
    expect(again("builds", false, ["vps-3"])).toEqual({ type: "builds" })
  })

  it("has builds wait only while none is left for them", () => {
    expect(buildsWait({ only: true, servers: [] })).toBe(true)
    expect(buildsWait({ only: true, servers: ["vps-1"] })).toBe(false)
    expect(buildsWait({ only: false, servers: [] })).toBe(false)
    expect(buildsWait(undefined)).toBe(false)
  })
})

describe("who can use a server", () => {
  it("clears and selects the whole list, except what another tool writes", () => {
    const services = [
      service("api", { here: true }),
      service("web", { here: true }),
      service("chart", { here: true, allowed: true, fixed: helm }),
      service("elsewhere"),
    ]
    const ticked = (form: ReturnType<typeof reservationForm>) =>
      names(services.filter((s) => isTicked(s, form)))
    const cleared = allowAll(services, reservationForm(false, services), false)
    expect(ticked(cleared)).toEqual(["chart"])
    expect(ticked(allowAll(services, cleared, true))).toEqual(["api", "web", "chart"])
  })

  it("starts with what runs on an open server, except what another tool writes", () => {
    const services = [
      service("api", { here: true }),
      service("chart", { here: true, fixed: helm }),
      service("web"),
    ]
    const form = reservationForm(false, services)
    expect(names(listed(services, form))).toStrictEqual(["api", "chart"])
    expect(names(addable(services, form))).toStrictEqual(["web"])
    expect(reservationRequest(services, form)).toStrictEqual({
      type: "chosen",
      services: [{ namespace: "shop", group: "apps", kind: "Deployment", name: "api" }],
    })
  })

  it("lists the permitted services first, and has nothing to review until one changes", () => {
    const services = [service("api", { here: true }), service("web", { here: true, allowed: true })]
    const form = reservationForm(true, services)
    expect(names(listed(services, form))).toStrictEqual(["web", "api"])
    expect(isChanged(services, form)).toBe(false)
    expect(isChanged(services, allowAll(services, form, true))).toBe(true)
  })

  it("asks for what is ticked and added", () => {
    const services = [service("api", { here: true }), service("web")]
    const [api, web] = services.map((s) => s.workload)
    if (!api || !web) throw new Error("two services")
    const form = add(tick(reservationForm(false, services), api, false), web)
    expect(reservationRequest(services, form)).toMatchObject({ services: [web] })
    expect(names(listed(services, form))).toStrictEqual(["web", "api"])
  })

  it("shows what another tool writes as it is, and never asks for it", () => {
    const services = [service("chart", { allowed: true, fixed: helm }), service("web")]
    const form = reservationForm(true, services)
    expect(names(services.filter((s) => isTicked(s, form)))).toStrictEqual(["chart"])
    expect(reservationRequest(services, form)).toMatchObject({ services: [] })
  })
})

describe("the labels of a server", () => {
  const row = (id: number, key: string, value = "") => ({ id, key, value })

  it.each(["disk", "a.b_c-d", "example.com/disk", "x".repeat(63)])("takes the name %s", (key) => {
    expect(validKey(key)).toBe(true)
  })

  it.each(["-disk", "disk.", "a/b/c", "Example.com/disk", "/disk", "a b", "x".repeat(64)])(
    "refuses the name %s",
    (key) => {
      expect(validKey(key)).toBe(false)
    },
  )

  it("says what is wrong with a row", () => {
    const rows = [
      row(0, "disk", "ssd"),
      row(1, "disk"),
      row(2, "a", "b c"),
      row(3, "", "x"),
      row(4, "topology.kubernetes.io/zone", "a"),
      row(5, ""),
    ]
    expect(rows.map((r) => labelProblem(r, rows))).toStrictEqual([
      undefined,
      "twice",
      "value",
      "key",
      "system",
      undefined,
    ])
  })

  it("names only the labels that change", () => {
    const rows = [row(0, "disk", "ssd"), row(1, "rack", "7"), row(2, "gpu"), row(3, "")]
    expect(labelChange({ disk: "hdd", rack: "7", old: "x" }, rows)).toStrictEqual({
      set: { disk: "ssd", gpu: "" },
      remove: ["old"],
    })
  })

  it("offers each label of the other servers once, except the names in use", () => {
    const servers: Pick<Schemas.NodeView, "labels">[] = [
      { labels: { disk: "ssd", gpu: "true" } },
      { labels: { disk: "ssd", zone: "a" } },
      { labels: { zone: "b" } },
    ]
    expect(labelsElsewhere(servers, [row(0, "gpu")])).toStrictEqual([
      ["disk", "ssd"],
      ["zone", "a"],
      ["zone", "b"],
    ])
  })
})
