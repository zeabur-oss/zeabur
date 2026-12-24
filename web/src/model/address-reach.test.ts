import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import {
  addressesOf,
  brokenAddresses,
  reachOf,
  unreachedHere,
  verdictOf,
} from "@/model/address-reach"
import type { BrowserCheck } from "@/model/browser-check"
import type { Overview } from "@/model/overview"
import { diagnosis } from "@/test/fixtures"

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

  test("a domain only this network knows is reached, one nobody reaches has no record", () => {
    const lab = route("app.example.lan", "unknown", missing)
    expect(reachOf(lab, browser("reachable"))).toEqual({ as: "reachable", browser: true })
    expect(reachOf(lab, browser("unreachable"))).toEqual({ as: "invalid", browser: false })
  })
})

test("an address that does not work is marked, unless it waits on the service", () => {
  const routes = [
    route("cdn.example.com", "unknown", elsewhere),
    route("shop.example.com", "ok"),
    route("api.example.com", "failed"),
    route("www.example.com", "unknown", missing),
    route("new.example.com", "unknown", issuing),
  ]
  expect([...brokenAddresses(routes, nothing, none)]).toEqual([
    "cdn.example.com",
    "api.example.com",
    "www.example.com",
  ])
  const waiting: Overview["waiting"] = new Map([["api.example.com", "cause"]])
  expect(brokenAddresses(routes, waiting, none).has("api.example.com")).toBe(false)
})

test("only this browser's own findings are added to the server's", () => {
  const unchecked = route("shop.example.com", "unknown")
  const failed = route("api.example.com", "failed")
  const hosts = (waiting: Overview["waiting"]) =>
    unreachedHere([unchecked, failed], waiting, browser("unreachable")).map((r) => r.address)
  expect(hosts(nothing)).toEqual(["shop.example.com"])
  expect(hosts(new Map([["shop.example.com", "noReplica"]]))).toEqual([])
})

test("a domain whose DNS record is missing or points elsewhere is a problem unless this browser reaches it", () => {
  const about = (severity: Schemas.DiagnosisSeverity) =>
    diagnosis({
      kind: "domain",
      severity,
      cause: { key: "diagnosis.domain.cause.elsewhere", params: { address: "shop.example.com" } },
    })
  expect(verdictOf(about("warn"), browser("reachable"))).toBe("works")
  expect(verdictOf(about("warn"), browser("unreachable"))).toBe("problem")
  expect(verdictOf(about("fail"), browser("reachable"))).toBe("works")
  expect(verdictOf(about("fail"), browser("unreachable"))).toBe("problem")
  expect(verdictOf(diagnosis(), browser("reachable"))).toBe("problem")

  expect(verdictOf(about("warn"), none)).toBe("checking")
  const again = (): BrowserCheck => ({ state: "checking", last: "unreachable" })
  expect(verdictOf(about("warn"), again)).toBe("problem")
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
