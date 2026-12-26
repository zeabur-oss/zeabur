import { describe, expect, test } from "bun:test"
import type { Schemas } from "@/api/client"
import {
  domainCheckLabel,
  cleanDomain,
  dnsSetup,
  domainEntries,
  filterDomains,
  generatedDomain,
  isDomain,
  isSslip,
  needsDns,
  plainFirst,
  recordsFor,
  recordType,
  traceOf,
  wildcardFor,
  domainPlace,
  entryAt,
} from "@/model/domains"
import type { PublicRoute } from "@/model/service"

const route = (host: string | undefined, https: boolean, path?: string): PublicRoute => ({
  host,
  path,
  ingress: "web",
  backend: "web",
  https,
})

describe("domainEntries", () => {
  test("a host is one entry with every path, and a route apart when another route also serves it", () => {
    const other = { ...route("a.example.com", true, "/docs"), ingress: "docs" }
    const entries = domainEntries([
      route("a.example.com", true, "/"),
      route("b.example.com", true),
      route("a.example.com", true, "/api"),
      other,
      route(undefined, false),
    ])
    expect(entries.map((e) => [e.key, e.paths.map((p) => p.path)])).toEqual([
      ["web/a.example.com", ["/", "/api"]],
      ["web/b.example.com", [undefined]],
      ["docs/a.example.com", ["/docs"]],
      ["web/", [undefined]],
    ])
  })
})

describe("plainFirst", () => {
  test("empty and single lists stay as they are", () => {
    expect(plainFirst([])).toEqual([])
    const one = [route("a.example.com", true)]
    expect(plainFirst(one)).toEqual(one)
  })
  test("moves hosts without HTTPS up, keeping order otherwise", () => {
    const routes = [
      route("a.example.com", true),
      route("b.example.com", false),
      route(undefined, false),
      route("c.example.com", false),
    ]
    expect(plainFirst(routes).map((r) => r.host)).toEqual([
      "b.example.com",
      "c.example.com",
      "a.example.com",
      undefined,
    ])
  })
})

describe("filterDomains", () => {
  const entries = domainEntries([
    route("shop.example.com", true, "/"),
    route("api.example.com", true, "/"),
    route("api.example.com", true, "/v1"),
  ])
  const hosts = (query: string) => filterDomains(entries, query).map((e) => e.host)
  test("matches the host or any of its paths, ignoring case", () => {
    expect(hosts(" ")).toEqual(["shop.example.com", "api.example.com"])
    expect(hosts("SHOP")).toEqual(["shop.example.com"])
    expect(hosts("/v1")).toEqual(["api.example.com"])
    expect(hosts("nothing")).toEqual([])
  })
})

const check = (more: Partial<Schemas.DomainCheck> = {}): Schemas.DomainCheck => ({
  records: [{ type: "A", value: "203.0.113.10" }],
  dns: "missing",
  setup: "invalid",
  ...more,
})

describe("recordsFor", () => {
  test("the server's records for the name, in their order and with their types", () => {
    expect(
      recordsFor("shop.example.com", [
        { type: "ALIAS", value: "edge.example.net" },
        { type: "A", value: "203.0.113.10" },
      ]),
    ).toEqual([
      { type: "ALIAS", name: "shop.example.com", value: "edge.example.net" },
      { type: "A", name: "shop.example.com", value: "203.0.113.10" },
    ])
  })
  test("nothing when no record is known", () => {
    expect(recordsFor("shop.example.com", [])).toEqual([])
  })
})

describe("wildcardFor", () => {
  test("one label under the suffix is covered by its wildcard", () => {
    expect(wildcardFor("web-shop.apps.example.com", ["example.com", "apps.example.com"])).toBe(
      "*.apps.example.com",
    )
  })
  test("deeper names, the suffix itself and other domains are not", () => {
    expect(wildcardFor("a.b.apps.example.com", ["apps.example.com"])).toBeUndefined()
    expect(wildcardFor("apps.example.com", ["apps.example.com"])).toBeUndefined()
    expect(wildcardFor("shop.example.com", ["apps.example.com"])).toBeUndefined()
    expect(wildcardFor("shop.example.com")).toBeUndefined()
  })
})

describe("sslip.io", () => {
  test("a name under an sslip.io suffix is one", () => {
    expect(isSslip("web-shop.203-0-113-7.sslip.io")).toBe(true)
    expect(isSslip("web.example.com")).toBe(false)
  })

  test("a wrong sslip.io name is a problem with the name, not a record to add", () => {
    const wrong = check({ dns: "elsewhere", resolved: ["5.172.238.20"], readAsAddress: true })
    expect(dnsSetup("web-5.172.238.20.4.sslip.io", wrong)).toEqual({
      as: "name",
      resolved: ["5.172.238.20"],
    })
  })

  test("a dashed sslip.io name that moved is a record to add, as any other domain", () => {
    const moved = check({ dns: "elsewhere", resolved: ["203.0.113.7"] })
    expect(dnsSetup("web-shop.203-0-113-7.sslip.io", moved).as).toBe("elsewhere")
  })
})

describe("dnsSetup", () => {
  test("pointing at the cluster is found, with the record that does it", () => {
    expect(dnsSetup("shop.example.com", check({ dns: "pointsHere" }))).toEqual({
      as: "found",
      records: [{ type: "A", name: "shop.example.com", value: "203.0.113.10" }],
    })
  })
  test("a lookup that failed is not a missing record", () => {
    expect(dnsSetup("shop.example.com", check({ dns: "unknown" })).as).toBe("unknown")
  })
  test("a missing record names the record to add", () => {
    expect(dnsSetup("shop.example.com", check())).toEqual({
      as: "missing",
      records: [{ type: "A", name: "shop.example.com", value: "203.0.113.10" }],
    })
  })
  test("a name under the suffix needs the wildcard, not its own record", () => {
    expect(dnsSetup("web.apps.example.com", check(), ["apps.example.com"])).toEqual({
      as: "missing",
      records: [{ type: "A", name: "*.apps.example.com", value: "203.0.113.10" }],
    })
  })
  test("another address is said with what it resolved to", () => {
    expect(
      dnsSetup("shop.example.com", check({ dns: "elsewhere", resolved: ["198.51.100.7"] })),
    ).toMatchObject({ as: "elsewhere", resolved: ["198.51.100.7"] })
  })
})

describe("needsDns", () => {
  test("until the domain points here, except a name that carries a wrong address", () => {
    expect(needsDns(check())).toBe(true)
    expect(needsDns(check({ dns: "elsewhere" }))).toBe(true)
    expect(needsDns(check({ dns: "unknown" }))).toBe(true)
    expect(needsDns(check({ dns: "pointsHere" }))).toBe(false)
    expect(needsDns(check({ dns: "elsewhere", readAsAddress: true }))).toBe(false)
  })
})

test("a domain with a broken path shows that path, whichever Service is checked first", () => {
  const checked = (
    backend: string,
    status: Schemas.HopStatus,
    { ingress = "web", step = "targetPort" as Schemas.HopStep } = {},
  ) => ({
    address: "a.example.com",
    via: { kind: "Ingress", name: ingress },
    status,
    hops: [{ step, status, message: { key: "trace.step.ready" as const } }],
    backend,
  })
  const of = (...routes: ReturnType<typeof checked>[]) =>
    traceOf(routes, { host: "a.example.com", ingress: "web" })?.backend
  expect(of(checked("web", "ok"), checked("api", "failed"))).toBe("api")
  expect(of(checked("web", "ok"), checked("api", "unknown"))).toBe("api")
  expect(of(checked("web", "ok"), checked("docs", "failed", { ingress: "docs" }))).toBe("web")
  expect(of(checked("web", "failed", { step: "ready" }), checked("api", "failed"))).toBe("api")
  expect(of()).toBeUndefined()
})

describe("the domain of new services", () => {
  const records = [{ type: "A", value: "203.0.113.10" }]
  const suffix = (name: string, more: Partial<Schemas.SuffixCheck> = {}): Schemas.SuffixCheck => ({
    name,
    probe: `probe.${name}`,
    dns: "pointsHere",
    ...more,
  })

  test("a typed domain is kept without its wildcard and closing dot", () => {
    expect(cleanDomain(" *.Apps.Example.com. ")).toBe("apps.example.com")
  })

  test("a single word or a path is not a domain", () => {
    expect(isDomain("apps.example.com")).toBe(true)
    expect(isDomain("localhost")).toBe(false)
    expect(isDomain("example.com/apps")).toBe(false)
  })

  test("the generated name in use wins, with its new address after the server moved", () => {
    const old = suffix("198-51-100-7.sslip.io", {
      sslip: "198.51.100.7",
      movedTo: "203-0-113-10.sslip.io",
    })
    expect(generatedDomain({ suffixes: [old], default: [], records })).toBe("203-0-113-10.sslip.io")
  })

  test("without one in use it is the install's, or made from the cluster's address", () => {
    const suffixes = [suffix("apps.example.com")]
    expect(generatedDomain({ suffixes, default: ["192-0-2-1.sslip.io"], records })).toBe(
      "192-0-2-1.sslip.io",
    )
    expect(generatedDomain({ suffixes, default: ["apps.example.com"], records })).toBe(
      "203-0-113-10.sslip.io",
    )
  })

  test("a cluster behind a name has no generated address", () => {
    const behindName = [{ type: "CNAME", value: "lb.example.com" }]
    expect(generatedDomain({ suffixes: [], default: [], records: behindName })).toBeUndefined()
  })
})

describe("the record type of a public address", () => {
  test("follows the address", () => {
    expect(recordType("", "203.0.113.10")).toBe("A")
    expect(recordType("A", "2001:db8::1")).toBe("AAAA")
    expect(recordType("A", "lb.example.com")).toBe("CNAME")
  })

  test("a type written by hand stays", () => {
    expect(recordType("ALIAS", "lb.example.com")).toBe("ALIAS")
  })
})

describe("the address of a domain's page", () => {
  const entries = domainEntries([
    { host: "a.example.com", ingress: "one", backend: "web" },
    { host: "a.example.com", ingress: "two", backend: "web" },
    { host: "b.example.com", ingress: "one", backend: "web" },
    { ingress: "one", backend: "web" },
  ])

  test("leads back to each domain, with the route only where two serve one host", () => {
    for (const entry of entries) {
      const { domain, route } = domainPlace(entry, entries)
      expect(entryAt(entries, domain, route)).toBe(entry)
    }
    expect(entries.map((entry) => domainPlace(entry, entries).route)).toEqual([
      "one",
      "two",
      undefined,
      undefined,
    ])
  })

  test("a domain the service does not have opens none", () => {
    expect(entryAt(entries, "c.example.com")).toBeUndefined()
    expect(entryAt(entries)).toBeUndefined()
  })
})

test("a pending domain check takes precedence over an unread trace", () => {
  expect(domainCheckLabel(true, true)).toBe("domain.checking")
  expect(domainCheckLabel(false, true)).toBe("domain.checkUnread")
  expect(domainCheckLabel(false, false)).toBe("domain.unknown")
})
