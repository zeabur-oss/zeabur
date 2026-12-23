import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { addressesOf, addressTroubles, reachOf } from "@/model/address-reach"
import type { BrowserCheck } from "@/model/browser-check"
import type { Overview } from "@/model/overview"

type Route = Schemas.RouteTraceView
type DomainCheck = Schemas.DomainCheck

const route = (
  address: string,
  status: Route["status"],
  domain?: DomainCheck,
  kind: Route["kind"] = "domain",
): Route => ({ kind, address, status, hops: [], via: { kind: "Ingress", name: "web" }, domain })

const records = [{ type: "A" as const, value: "203.0.113.10" }]
const missing: DomainCheck = { dns: "missing", records, setup: "invalid" }
const elsewhere: DomainCheck = {
  dns: "elsewhere",
  records,
  resolved: ["198.51.100.7"],
  setup: "elsewhere",
}
const issuing: DomainCheck = {
  dns: "pointsHere",
  records,
  certificate: { health: "progress", name: "shop-tls", conditions: [] },
  setup: "pending",
}

const none = () => undefined
const browser = (state: "reachable" | "unreachable") => (): BrowserCheck => ({ state, at: 0 })
const nothing: Overview["waiting"] = new Map()

describe("reachOf", () => {
  test("a domain the cluster cannot check takes the browser's answer", () => {
    const shop = route("shop.example.com", "unknown")
    expect(reachOf(shop, browser("reachable"))).toEqual({ as: "reachable", browser: true })
    expect(reachOf(shop, browser("unreachable"))).toEqual({ as: "unreachable", browser: true })
    expect(reachOf(shop, none)).toEqual({ as: "unknown", browser: false })
  })

  test("a certificate still issuing is waited for, whatever the browser says", () => {
    const shop = route("shop.example.com", "unknown", issuing)
    expect(reachOf(shop, browser("unreachable")).as).toBe("issuing")
  })

  test("a check that failed is said even while the certificate is issuing", () => {
    expect(reachOf(route("shop.example.com", "failed", issuing), none).as).toBe("unreachable")
  })

  test("the cluster reaching a domain outweighs what its setup says", () => {
    expect(reachOf(route("shop.example.com", "ok", issuing), none).as).toBe("reachable")
  })

  test("a domain pointing elsewhere is said so unless the browser reaches it", () => {
    const shop = route("shop.example.com", "unknown", elsewhere)
    expect(reachOf(shop, none).as).toBe("elsewhere")
    expect(reachOf(shop, browser("reachable")).as).toBe("reachable")
  })
})

describe("addressTroubles", () => {
  test("names what is wrong with each address, worst first", () => {
    const troubles = addressTroubles(
      [
        route("cdn.example.com", "unknown", elsewhere),
        route("shop.example.com", "ok"),
        route("api.example.com", "failed"),
        route("www.example.com", "unknown", missing),
      ],
      nothing,
      none,
    )
    expect(troubles.map((t) => [t.route.address, t.what, t.tone])).toEqual([
      ["www.example.com", "notSetUp", "fail"],
      ["api.example.com", "unreachable", "fail"],
      ["cdn.example.com", "elsewhere", "warn"],
    ])
  })

  test("a private address that fails is one too", () => {
    const db = route("db.shop.svc.cluster.local", "failed", undefined, "private")
    expect(addressTroubles([db], nothing, none).map((t) => t.what)).toEqual(["unreachable"])
  })

  test("what only this browser cannot reach is a warning", () => {
    const shop = route("shop.example.com", "unknown")
    expect(addressTroubles([shop], nothing, browser("unreachable"))[0]?.tone).toBe("warn")
  })

  test("an address that waits on a cause said elsewhere is left out", () => {
    const waiting: Overview["waiting"] = new Map([["shop.example.com", "cause"]])
    expect(addressTroubles([route("shop.example.com", "failed")], waiting, none)).toEqual([])
  })

  test("a certificate being issued needs nobody", () => {
    expect(addressTroubles([route("a.example.com", "unknown", issuing)], nothing, none)).toEqual([])
  })
})

test("a domain that works comes before one that does not, a wildcard last, private ones apart", () => {
  const { domains, privates } = addressesOf([
    route("web.shop.svc.cluster.local", "ok", undefined, "private"),
    route("*.example.com", "ok"),
    route("api.example.com", "failed"),
    route("new.example.com", "unknown"),
    route("shop.example.com", "ok"),
  ])
  expect(domains.map((r) => r.address)).toEqual([
    "shop.example.com",
    "new.example.com",
    "api.example.com",
    "*.example.com",
  ])
  expect(privates.map((r) => r.address)).toEqual(["web.shop.svc.cluster.local"])
})
