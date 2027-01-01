import { describe, expect, test } from "bun:test"
import { createElement, Fragment } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import { serverState } from "@/components/server-state"
import { leaseState } from "@/routes/cluster/health"
import { translator, type Sentence } from "@/i18n"
import { en } from "@/i18n/en"
import type { Release } from "@/model/update-check"
import type { Schemas } from "@/api/client"
import { eolItem, skewItem, updateItem } from "@/components/cluster-attention"
import { componentsBehind, missingChecks, nodeItems } from "@/routes/cluster/attention"

const t = translator(en)
const release = (version: string): Release => ({
  version,
  url: `https://example.test/${version}`,
  prerelease: false,
  security: false,
})
const running = { version: "0.1.1", updateCheck: true, installedBy: "helm" } as const

describe("updateItem", () => {
  test("a normal release is a warning that stays off Home", () => {
    const item = updateItem(t, running, {
      latest: release("0.2.0"),
      security: [],
      health: "warn",
      upgrade: [],
    })
    expect(item.health).toBe("warn")
    expect(item.text).toBe("Zeabur 0.2.0 is out")
    expect(item.detail).toBe("Run helm upgrade with the new chart version.")
    expect(item.lift).toBe(false)
  })

  test("a security release fails, names the fixed versions and goes to Home", () => {
    const fixes = [release("0.1.3"), release("0.1.2")]
    const item = updateItem(t, running, {
      latest: release("0.2.0"),
      security: fixes,
      health: "fail",
      upgrade: [],
    })
    expect(item.health).toBe("fail")
    expect(item.text).toBe("Zeabur 0.1.1 has known security problems")
    expect(item.detail).toContain("Fixed in v0.1.3, v0.1.2.")
    expect(item.detail).toContain("helm upgrade")
    expect(item.lift).toBe(true)
  })

  test("a security release links the notes of each release that fixes it", () => {
    const fixes = [release("0.1.3"), release("0.1.2")]
    const item = updateItem(t, running, {
      latest: release("0.2.0"),
      security: fixes,
      health: "fail",
      upgrade: [],
    })
    const html = renderToStaticMarkup(createElement(Fragment, null, item.link))
    expect(html).toContain('href="https://example.test/0.1.3"')
    expect(html).toContain('href="https://example.test/0.1.2"')
    expect(html).toContain("v0.1.2 release notes")
  })

  test("zeaburctl is named as itself and has no install step beyond its own", () => {
    const local = { ...running, installedBy: "zeaburctl" } as const
    const item = updateItem(t, local, {
      latest: release("0.2.0"),
      security: [],
      health: "warn",
      upgrade: [],
    })
    expect(item.text).toBe("zeaburctl 0.2.0 is out")
    expect(item.detail).toBe("Update zeaburctl and run zeaburctl ui again.")
  })

  test("an unknown install method leaves out the install step", () => {
    const item = updateItem(
      t,
      { version: "0.1.1", updateCheck: true },
      {
        latest: release("0.2.0"),
        security: [],
        health: "warn",
        upgrade: [],
      },
    )
    expect(item.detail).toBe("")
  })
})

describe("componentsBehind", () => {
  test("nothing behind is no item", () => {
    expect(componentsBehind({ items: [{ installations: [] }] }, t)).toBeUndefined()
    expect(componentsBehind(undefined, t)).toBeUndefined()
  })

  test("an old Zeabur Builder is not said to still run", () => {
    const old = (component: string): Schemas.Installation => ({
      component,
      displayName: component,
      source: "zeabur",
      running: true,
      version: "0.3.9",
      tested: "0.5.0",
      upgrade: "behind-minor",
    })
    const detail = (...names: string[]) =>
      componentsBehind({ items: [{ installations: names.map(old) }] }, t)?.detail
    expect(detail("zeabur-builder")).toBe(
      '"Build again" and folder uploads may not work until you update Zeabur Builder. Upgrade it under Components.',
    )
    expect(detail("velero", "zeabur-builder")).toBe(detail("zeabur-builder"))
    expect(detail("velero")).toContain("It still runs")
  })
})

const date = (d: string) => d
const quiet = { minor: "1.30", attention: [], skew: [] }

describe("version items", () => {
  test("end of life comes from the server's finding, with its health", () => {
    const past = eolItem(t, date, {
      ...quiet,
      attention: [{ state: "end-of-life", health: "fail" }],
      release: { endOfLifeOn: "2025-06-28" },
    })
    expect(past).toMatchObject({ health: "fail" })
    expect(past?.text).toContain("2025-06-28")
    expect(past?.lift).toBe(true)
    const soon = eolItem(t, date, {
      ...quiet,
      attention: [{ state: "maintenance", health: "warn" }],
      release: { endOfLifeOn: "2026-12-28" },
    })
    expect(soon?.lift).toBe(false)
    expect(soon).toMatchObject({ health: "warn" })
    expect(soon?.detail).toContain("After that it gets no security fixes.")
  })

  test("nothing to say without a finding", () => {
    expect(eolItem(t, date, quiet)).toBe(undefined)
    expect(eolItem(t, date, undefined)).toBe(undefined)
    expect(skewItem(t, quiet)).toBe(undefined)
  })

  test("kubelets past the supported skew are one item that names them", () => {
    const skew: Schemas.NodeSkew[] = [
      { node: "a", kubeletVersion: "v1.27.1", unsupported: true },
      { node: "b", kubeletVersion: "v1.27.1", unsupported: true },
      { node: "c", kubeletVersion: "v1.30.1", unsupported: false },
    ]
    const item = skewItem(t, { skew })
    expect(item?.members?.map((m) => m.label)).toStrictEqual(["a", "b"])
    expect(skewItem(t, { skew: skew.slice(0, 1) })?.members).toBe(undefined)
  })
})

describe("node items", () => {
  const says = (sentence: Sentence) => `${sentence.key} at ${sentence.params?.percent}%`
  const at = (node: string) => ({ node, issues: [] })
  const group = (over: Partial<Schemas.NodeIssueGroup>): Schemas.NodeIssueGroup => ({
    kind: "reservedMemory",
    health: "warn",
    problem: false,
    says: [
      { key: "memory", params: { percent: "169" } },
      { key: "cpu", params: { percent: "105" } },
    ],
    nodes: [at("a")],
    ...over,
  })

  test("a server that is out of room is one item that says everything it has too little of", () => {
    const [item, ...rest] = nodeItems(t, says, { attention: [group({})] })
    expect(rest).toEqual([])
    expect(item?.text).toContain("a ")
    expect(item?.detail).toContain("Memory at 169% and cpu at 105%.")
    expect(item?.members).toBeUndefined()
  })

  test("several servers are named", () => {
    const [item] = nodeItems(t, says, { attention: [group({ nodes: [at("a"), at("b")] })] })
    expect(item?.members?.map((m) => m.label)).toEqual(["a", "b"])
  })

  const down = group({
    kind: "notReady",
    health: "fail",
    problem: true,
    says: [{ key: "sentence.nodeIssue.notReady" }],
  })

  test("a server that is down is listed next to an old empty list of problems", () => {
    const [item] = nodeItems(t, () => "not ready", { attention: [down] }, [])
    expect(item).toMatchObject({
      health: "fail",
      text: "a needs attention",
      detail: "Not ready.",
    })
  })

  test("a server that is down is said once when the problems name it", () => {
    const problems = [{ nodes: [{ name: "a" }] }]
    expect(nodeItems(t, says, { attention: [down] }, problems)).toEqual([])
    const both = { ...down, nodes: [at("a"), at("b")] }
    expect(nodeItems(t, says, { attention: [both] }, problems)).toHaveLength(1)
  })
})

describe("all clear", () => {
  const read = <T>(data: T) => ({ data, error: null, isSuccess: true })
  const all = {
    problems: read({ errors: [] }),
    upgrades: read({ errors: [] }),
    nodes: read<Pick<Schemas.NodeList, "errors" | "usageError" | "diskError">>({ errors: [] }),
    capabilities: read({}),
  }
  const status = (code: number): Schemas.Status => ({ code, reason: "", message: "" })

  test("an incomplete check names the source and tells a refusal from a failed read", () => {
    expect(
      missingChecks(t, {
        ...all,
        nodes: read({ errors: [status(403)] }),
        upgrades: read({ errors: [status(500)] }),
      }),
    ).toEqual(["the upgrade plans", "the servers (permission denied)"])
  })
  const allChecked = (sources: Parameters<typeof missingChecks>[1]) =>
    missingChecks(t, sources).length === 0
  test("every source was read", () => {
    expect(allChecked(all)).toBe(true)
  })

  test.each(["problems", "upgrades", "nodes", "capabilities"] as const)(
    "is not said when the last read of %s failed, whatever an earlier one gave",
    (source) => {
      const failed = { ...all[source], error: new Error("down"), isSuccess: false }
      expect(allChecked({ ...all, [source]: failed })).toBe(false)
    },
  )

  test.each(["problems", "upgrades", "nodes"] as const)(
    "is not said when a part of %s was not read",
    (source) => {
      expect(allChecked({ ...all, [source]: read({ errors: [status(403)] }) })).toBe(false)
    },
  )

  test("metrics that failed are not metrics that are not installed", () => {
    const usage = (code: number) => read({ errors: [], usageError: status(code) })
    expect(allChecked({ ...all, nodes: usage(503) })).toBe(false)
    expect(allChecked({ ...all, nodes: usage(404) })).toBe(true)
  })
})

test("reservations show the resource and share even above capacity", () => {
  expect(
    serverState(t, {
      conditions: [],
      issues: [
        { kind: "reservedCpu", health: "warn", share: 1.12 },
        { kind: "reservedMemory", health: "warn", share: 0.94 },
      ],
    }).words,
  ).toMatch(/CPU.*112%.*memory.*94%/i)
})

test("a lease with no renewal cannot give a last renewal time", () => {
  const t = translator(en)
  expect(leaseState(t, { current: false })).toContain("Never renewed")
  expect(leaseState(t, { current: false, renewedAt: "2026-01-01T01:00:00Z" })).toContain(
    "last renewed",
  )
})
