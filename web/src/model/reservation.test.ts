import { describe, expect, it } from "bun:test"

import type { Schemas } from "@/api/client"
import {
  add,
  addable,
  isChanged,
  isTicked,
  labelChange,
  labelProblem,
  labelsElsewhere,
  listed,
  reservationForm,
  reservationRequest,
  tick,
  unticked,
  validForm,
  validKey,
} from "@/model/reservation"

const service = (
  name: string,
  state: Partial<Schemas.ReservationService> = {},
): Schemas.ReservationService => ({
  workload: { namespace: "shop", kind: "Deployment", name },
  here: false,
  allowed: false,
  ...state,
})

const helm = { type: "tool", tool: "Helm" } as const

const reservation = (
  services: Schemas.ReservationService[],
  taint?: Schemas.ReservationTaint,
): Schemas.Reservation => ({
  id: "cluster/nodes/vps-3/reservation",
  services,
  others: [],
  taint,
})

const names = (services: Schemas.ReservationService[]) => services.map((s) => s.workload.name)

describe("who can use a server", () => {
  it("starts with what runs on an open server, except what another tool writes", () => {
    const data = reservation([
      service("api", { here: true }),
      service("chart", { here: true, fixed: helm }),
      service("web"),
    ])
    const form = { ...reservationForm(data), who: "chosen" as const }
    expect(names(listed(data.services, form))).toStrictEqual(["api", "chart"])
    expect(names(addable(data.services, form))).toStrictEqual(["web"])
    expect(names(unticked(data.services, form))).toStrictEqual(["chart"])
    expect(reservationRequest(data.services, form)).toStrictEqual({
      type: "chosen",
      services: [{ namespace: "shop", kind: "Deployment", name: "api" }],
      now: false,
      taint: undefined,
    })
  })

  it("starts with the permitted services of a reserved one, and keeps another tool's taint", () => {
    const taint = { key: "nvidia.com/gpu", value: "present", now: true, own: false }
    const data = reservation(
      [service("api", { allowed: true }), service("web", { here: true })],
      taint,
    )
    const form = reservationForm(data)
    expect(form).toMatchObject({
      who: "chosen",
      now: true,
      mark: { key: "nvidia.com/gpu", value: "present" },
    })
    expect(names(unticked(data.services, form))).toStrictEqual(["web"])
  })

  it("lists the permitted services first, and has nothing to review until one changes", () => {
    const taint = { key: "dedicated", value: "vps-3", now: false, own: true }
    const data = reservation(
      [service("api", { here: true }), service("web", { here: true, allowed: true })],
      taint,
    )
    const form = reservationForm(data)
    expect(names(listed(data.services, form))).toStrictEqual(["web", "api"])
    expect(isChanged(data, form)).toBe(false)
    expect(isChanged(data, { ...form, now: true })).toBe(true)
    expect(isChanged(data, { ...form, who: "all" })).toBe(true)
  })

  it("asks for what is ticked and added, and for nothing more when all may use it", () => {
    const services = [service("api", { here: true }), service("web")]
    const [api, web] = services.map((s) => s.workload)
    let form = { ...reservationForm(reservation(services)), who: "chosen" as const }
    if (!api || !web) throw new Error("two services")
    form = { ...add(tick(form, api, false), web), who: "chosen" }
    expect(reservationRequest(services, form)).toMatchObject({ services: [web] })
    expect(names(listed(services, form))).toStrictEqual(["web", "api"])
    expect(reservationRequest(services, { ...form, who: "all" })).toStrictEqual({ type: "all" })
  })

  it("leaves out what another tool writes once the taint is one it does not allow", () => {
    const taint = { key: "gpu", value: "a", now: false, own: false }
    const chart = service("chart", { allowed: true, fixed: helm })
    const agent = service("agent", { allowed: true, fixed: { type: "everywhere" } })
    const form = reservationForm(reservation([chart, agent], taint))
    const ticked = (key: string) =>
      [chart, agent].filter((s) => isTicked(s, { ...form, mark: { key, value: "a" } }))
    expect(names(ticked("gpu"))).toStrictEqual(["chart", "agent"])
    expect(names(ticked("other"))).toStrictEqual(["agent"])
  })

  it("refuses a taint Kubernetes refuses, only while it is used", () => {
    const form = {
      ...reservationForm(reservation([])),
      who: "chosen" as const,
      mark: { key: "", value: "" },
    }
    expect(validForm(form)).toBe(false)
    expect(validForm({ ...form, who: "all" })).toBe(true)
    expect(validForm({ ...form, mark: { key: "nvidia.com/gpu", value: "present" } })).toBe(true)
    expect(validForm({ ...form, mark: { key: "gpu", value: "a b" } })).toBe(false)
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
