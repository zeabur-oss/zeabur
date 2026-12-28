import { describe, test, expect } from "bun:test"

import type { Schemas } from "@/api/client"
import { actionOf, describe as describePlan } from "@/components/plan/describe"
import { failureOf } from "@/components/plan/failure"
import { projectGlyphs } from "@/components/project-icon"
import * as fx from "@/test/fixtures"
import type { Translate } from "@/i18n"
import { en } from "@/i18n/en"
import {
  pausingOf,
  buildLimitProblem,
  buildLimitsChange,
  buildNumber,
  buildQuantity,
  projectMention,
  compareProjects,
  matchesProject,
  mayAdopt,
  newProjectProblem,
  mayChange,
  otherNamespaces,
  projectRank,
  projectState,
  readable,
  projectIcons,
  projectNameFrom,
  projectTitle,
  standing,
  type ProjectOrder,
} from "@/model/project"
import type { Health, Service } from "@/model/service"
import { destinationOf } from "@/model/destination"

const english: Translate = (key, ...args) => {
  const message = en[key] as string | ((...a: unknown[]) => string)
  return typeof message === "function" ? message(...args) : message
}

const summary = (
  name: string,
  more: Partial<Schemas.ProjectSummary> = {},
): Schemas.ProjectSummary => ({
  id: `projects/${name}`,
  origin: { apiVersion: "v1", kind: "Namespace", name },
  name,
  adopted: false,
  system: false,
  ...more,
})

const answer = (code: number): Schemas.Status => ({ code, reason: "", message: "" })

const empty = { objects: [], impact: [], warnings: [] }

describe("the namespaces that are not projects", () => {
  test("are listed without the system ones until asked for", () => {
    const items = [
      summary("shop", { adopted: true }),
      summary("blog"),
      summary("kube-system", { system: true }),
    ]
    expect(otherNamespaces(items, false).map((p) => p.name)).toStrictEqual(["blog"])
    expect(otherNamespaces(items, true).map((p) => p.name)).toStrictEqual(["blog", "kube-system"])
  })

  test("leave out only those that kube-apiserver says the person may not read", () => {
    const items = [
      summary("blog", { canRead: { allowed: true } }),
      summary("hr", { canRead: { allowed: false, denied: true } }),
      summary("legacy", { canRead: { allowed: false } }),
    ]
    expect(otherNamespaces(items, true).map((p) => p.name)).toStrictEqual(["blog", "legacy"])
  })
})

describe("the list of projects", () => {
  test("leaves out the projects the person may not read", () => {
    const listed = [
      summary("shop", { adopted: true }),
      summary("hr", { adopted: true, workloads: { error: answer(403) } }),
    ]
    expect(readable(listed).map((p) => p.name)).toStrictEqual(["shop"])
  })

  test("names a project by its display name, else its namespace", () => {
    expect(projectTitle(summary("shop", { displayName: "Web shop" }), "shop")).toBe("Web shop")
    expect(projectTitle(summary("shop"), "shop")).toBe("shop")
    expect(projectTitle(undefined, "shop")).toBe("shop")
  })
})

describe("adopting and letting go, as a plan", () => {
  test("letting go says nothing in the namespace is deleted, and adopting that nothing changes", () => {
    const unadopt = describePlan(english, { changes: [{ op: "unadopt" }] }, empty, () => undefined)
    expect(unadopt.lines.join(" ")).toMatch(/Nothing in it is deleted/)
    expect(unadopt.action).toBe("Stop showing as a project")
    const adopt = describePlan(english, { changes: [{ op: "adopt" }] }, empty, () => undefined)
    expect(adopt.lines.join(" ")).toMatch(/Nothing in it changes/)
    expect(actionOf(english, { changes: [{ op: "details" }] })).toBe("Save details")
  })

  test("the review names the Builder grant only when the plan writes it", () => {
    const target = {
      kind: "RoleBinding",
      name: "zeabur-builder",
      apiVersion: "rbac.authorization.k8s.io/v1",
      plural: "rolebindings",
    }
    for (const op of ["createProject", "adopt", "unadopt"] as const) {
      const object = fx.plannedObject({
        target,
        ...(op === "unadopt" ? { write: { type: "delete" as const, uid: "grant" } } : {}),
      })
      const plan = describePlan(
        english,
        { changes: [{ op }] },
        { ...empty, objects: [object] },
        () => undefined,
      )
      expect(plan.lines.join(" ")).toContain(op === "unadopt" ? "zeabur-builder" : "Zeabur Builder")
    }
  })

  test("after the change, View goes to the project, the list or the settings", () => {
    expect(destinationOf("shop", [{ op: "adopt" }], undefined)).toBe("/projects/shop")
    expect(destinationOf("shop", [{ op: "unadopt" }], undefined)).toBe("/projects")
    expect(destinationOf("shop", [{ op: "details" }], undefined)).toBe("/projects/shop/settings")
  })

  test("a system namespace's refusal is told by its type, and reviewing again cannot help", () => {
    const f = failureOf(english, "en", {
      type: "/problems/system-namespace",
      title: "This namespace is reserved",
      status: 422,
      detail: "kube-system is a namespace Kubernetes keeps for its own components.",
      fix: en["problem.fix.system-namespace"],
      kind: "system-namespace",
      summary: { key: "problem.summary.system-namespace", params: { name: "kube-system" } },
    })
    expect(f.title).toBe("kube-system is reserved for Kubernetes or Zeabur OSS.")
    expect(f.review).toBe(false)
  })
})

describe("without the right to patch the namespace", () => {
  test("the details are read-only only when the rules say no", () => {
    expect(mayChange({ canChange: { allowed: false, denied: true } })).toBe(false)
    expect(mayChange({ canChange: { allowed: true } })).toBe(true)
    // Another authorizer may allow it: the plan's dry run decides.
    expect(mayChange({ canChange: { allowed: false } })).toBe(true)
  })

  test("adopting follows its own answer, which can say no where the details say yes", () => {
    expect(mayAdopt({ canAdopt: { allowed: false, denied: true } })).toBe(false)
    expect(mayAdopt({ canAdopt: { allowed: false } })).toBe(true)
  })

  test("the help says what else the role allows", () => {
    expect(en["access.alsoLabels"]).toMatch(/pod-security\.kubernetes\.io/)
  })
})

test("every built-in icon has a glyph, in the picker's order", () => {
  expect<string[]>([...projectIcons]).toStrictEqual(Object.keys(projectGlyphs))
})

describe("the projects list", () => {
  const summary = (
    name: string,
    failing: number,
    services: Schemas.ServiceSummary[] = [],
    extra: Partial<Schemas.ProjectSummary> = {},
  ): Schemas.ProjectSummary => ({
    id: `projects/${name}`,
    name,
    adopted: true,
    system: false,
    origin: { apiVersion: "v1", kind: "Namespace", name },
    workloads: {
      health: {
        services: 2,
        healthy: 2 - failing,
        failing,
        warning: 0,
        progressing: 0,
        worst: failing > 0 ? "fail" : "ok",
      },
      paused: false,
      services,
      domains: { items: [] },
      errors: [],
    },
    ...extra,
  })

  test("the search reads the name, the display name and the domains", () => {
    const shop = summary("shop", 0, [], { displayName: "Storefront" })
    const { workloads } = shop
    if (!workloads || "error" in workloads) throw new Error("no workloads")
    const domains = { items: [{ host: "Buy.example.com", url: "https://buy.example.com" }] }
    const open = { ...shop, workloads: { ...workloads, domains } }
    expect(matchesProject(shop, "")).toBe(true)
    expect(matchesProject(shop, "sho")).toBe(true)
    expect(matchesProject(shop, "storefront")).toBe(true)
    expect(matchesProject(open, "buy.example")).toBe(true)
    expect(matchesProject(shop, "blog")).toBe(false)
  })

  test("each order puts what it asks for first, and a project without a value last", () => {
    const at = (project: Schemas.ProjectSummary, changedAt: string) =>
      ({ ...project, workloads: { ...project.workloads, changedAt } }) as Schemas.ProjectSummary
    const list = [
      at(summary("blog", 0), "2026-10-20T08:00:00Z"),
      summary("api", 0),
      at(summary("shop", 1), "2026-10-21T08:00:00Z"),
    ]
    const use = new Map([
      ["api", { cpuMillicores: 0, memoryBytes: 300 }],
      ["blog", { cpuMillicores: 50, memoryBytes: 200 }],
    ])
    const names = (order: ProjectOrder) =>
      list.toSorted((a, b) => compareProjects(a, b, order, use)).map((p) => p.name)
    expect(names("attention")).toEqual(["shop", "api", "blog"])
    expect(names("name")).toEqual(["api", "blog", "shop"])
    expect(names("changed")).toEqual(["shop", "blog", "api"])
    expect(names("memory")).toEqual(["api", "blog", "shop"])
    expect(names("cpu")).toEqual(["blog", "api", "shop"])
  })

  test("the state is the worst thing in the project, by name when it is one service", () => {
    const service = (name: string, health: Health) => ({ name, health }) as Schemas.ServiceSummary
    const state = (
      counts: Partial<Schemas.ProjectHealth>,
      services: Schemas.ServiceSummary[] = [],
      worst: Health = "ok",
      paused = false,
    ) =>
      projectState({
        ...summary("shop", 0),
        workloads: {
          health: {
            services: 2,
            healthy: 0,
            failing: 0,
            warning: 0,
            progressing: 0,
            worst,
            ...counts,
          },
          paused,
          services,
          domains: { items: [] },
          errors: [],
        },
      })
    const both = [service("api", "fail"), service("web", "progress")]
    expect(state({ failing: 1, progressing: 1 }, both, "fail")).toMatchObject({
      word: "failing",
      service: "api",
    })
    expect(state({ failing: 2 }, both, "fail")).toMatchObject({ word: "failing", count: 2 })
    expect(state({ failing: 2 }, both, "fail")).not.toHaveProperty("service", "api")
    expect(state({ progressing: 1 }, both, "progress")).toMatchObject({
      word: "rolling",
      service: "web",
    })
    // One counts, and two have it: a database's own workload is not the service that fails.
    expect(state({ failing: 1 }, [service("db", "fail"), service("api", "fail")], "fail")).toEqual({
      word: "failing",
      health: "fail",
      count: 1,
    })
    expect(state({}, [], "ok", true)?.word).toBe("paused")
    expect(state({}, [])?.word).toBe("running")
    expect(state({ services: 0 })?.word).toBe("empty")
  })
})

describe("a new project's name", () => {
  test("is a DNS label, not Kubernetes' own, and not a namespace already there", () => {
    expect(newProjectProblem("shop", ["web"])).toBeUndefined()
    expect(newProjectProblem("2024-archive", [])).toBeUndefined()
    expect(newProjectProblem("", [])).toBe("empty")
    expect(newProjectProblem("Shop", [])).toBe("invalid")
    expect(newProjectProblem("shop-", [])).toBe("invalid")
    expect(newProjectProblem("a".repeat(64), [])).toBe("long")
    expect(newProjectProblem("web", ["web"])).toBe("taken")
  })
})

describe("the name in the cluster, made from what the project is called", () => {
  test.each([
    ["Online Shop", [], "online-shop"],
    ["  Café & Bar!  ", [], "cafe-bar"],
    ["線上商店 shop", [], "shop"],
    ["Shop", ["shop", "shop-2"], "shop-3"],
    ["線上商店", [], ""],
  ])("%s", (title, taken, name) => {
    expect(projectNameFrom(title, taken)).toBe(name)
  })

  test("a long one is still a name after its number", () => {
    const long = projectNameFrom("a".repeat(80), [])
    expect(newProjectProblem(projectNameFrom("a".repeat(80), [long]), [long])).toBeUndefined()
  })
})

describe("a project named in a sentence", () => {
  test("by its title, with the namespace beside it when they differ", () => {
    expect(projectMention({ name: "shop", displayName: "Shop" }, "shop")).toStrictEqual({
      title: "Shop",
      namespace: "shop",
    })
    expect(projectMention({ name: "blog" }, "blog")).toStrictEqual({ title: "blog" })
    expect(projectMention(undefined, "blog")).toStrictEqual({ title: "blog" })
  })
})

describe("a project's build limits", () => {
  test("a saved limit shows as GiB and cores, and is written as Kubernetes keeps it", () => {
    expect(["1536Mi", "2Gi", "1G"].map((q) => buildNumber("buildMemory", q))).toEqual([
      "1.5",
      "2",
      "0.931",
    ])
    expect(["500m", "2", "1.25"].map((q) => buildNumber("buildCpu", q))).toEqual([
      "0.5",
      "2",
      "1.25",
    ])
    expect(["1.5", "2", "0.1"].map((n) => buildQuantity("buildMemory", n))).toEqual([
      "1536Mi",
      "2Gi",
      "102Mi",
    ])
    expect(["0.5", "2"].map((n) => buildQuantity("buildCpu", n))).toEqual(["500m", "2"])
  })

  test("a number is above zero, and at most what the largest server has", () => {
    const node = { maxBuildMemoryBytes: 4 * 2 ** 30, maxBuildCpuMillicores: 2000 }
    expect(buildLimitProblem("buildMemory", "8", node)).toBe("tooLarge")
    expect(buildLimitProblem("buildMemory", "4", node)).toBeUndefined()
    expect(buildLimitProblem("buildCpu", "2.5", node)).toBe("tooLarge")
    expect(buildLimitProblem("buildMemory", "64", {})).toBeUndefined()
    for (const bad of ["0", "-1", "2Gi", "two", ".", "0.0001"])
      expect(buildLimitProblem("buildMemory", bad, node)).toBe("invalid")
  })

  test("an empty field is left out, so its annotation is removed", () => {
    expect(buildLimitsChange({ buildMemory: " 2Gi ", buildCpu: "" })).toEqual({
      op: "buildLimits",
      buildMemory: "2Gi",
      buildCpu: undefined,
    })
  })

  test("the plan names the build limits", () => {
    const said = describePlan(
      english,
      { changes: [{ op: "buildLimits", buildMemory: "2Gi" }] },
      empty,
      () => undefined,
    )
    expect(said.lines.join(" ")).toMatch(/build memory and CPU/)
    expect(said.action).toBe("Save build limits")
  })
})

describe("the order of projects", () => {
  test("puts a project not read this time with the ones that need a look", () => {
    const project = (name: string, fields: Partial<Schemas.ProjectSummary>) =>
      ({ name, ...fields }) as Schemas.ProjectSummary
    const read = (worst: Health, errors: Schemas.Status[] = []) => ({
      health: { worst } as Schemas.ProjectHealth,
      paused: false,
      services: [],
      domains: { items: [] },
      errors,
    })
    const ranked = [
      project("ok", { workloads: read("ok") }),
      project("partly", { workloads: read("ok", [answer(403)]) }),
      project("failing", { workloads: read("fail", [answer(503)]) }),
      project("unread", { workloads: { error: answer(503) } }),
      project("refused", { workloads: { error: answer(403) } }),
    ].map((p) => [p.name, standing(p)])
    expect(Object.fromEntries(ranked)).toStrictEqual({
      ok: "ok",
      partly: "partial",
      failing: "fail",
      unread: "unread",
      refused: undefined,
    })
    expect(projectRank(project("unread", { workloads: { error: answer(503) } }))).toBeLessThan(
      projectRank(project("ok", { workloads: read("ok") })),
    )
  })
})

describe("Pausing a project", () => {
  const service = (kind: Service["kind"], name: string, rest: Partial<Service> = {}) =>
    fx.service({ kind, name, replicas: { ready: 1, desired: 1 }, ...rest })
  test("scaling rules still control their services", () => {
    const rules: Schemas.ProjectScaling = {
      id: "shop",
      canCreate: { allowed: true },
      errors: [],
      items: [
        {
          name: "hours",
          workload: { kind: "Deployment", name: "web" },
          minimum: 0,
          maximum: 4,
          triggers: [],
          queue: false,
          state: "active",
        },
      ],
      horizontal: [{ kind: "StatefulSet", name: "queue" }],
    }
    const services = [
      service("Deployment", "web"),
      service("StatefulSet", "queue"),
      service("Deployment", "queue"),
    ]
    const result = pausingOf(services, rules)
    expect(result.pausable).toEqual([services[2]])
    expect(result.scaled).toEqual(["web", "queue"])
  })

  test("stops what can be scaled, and names what still runs and why", () => {
    const argo = { provenance: { tool: "Argo CD" as const } }
    const schedule = {
      cron: "@daily",
      suspended: true,
      concurrency: "allow" as const,
      keepFailed: 1,
      keepSucceeded: 3,
    }
    const { pausable, scheduled, managed, others } = pausingOf([
      service("Deployment", "web"),
      service("StatefulSet", "queue"),
      service("Deployment", "stopped", { replicas: { ready: 0, desired: 0 } }),
      service("Deployment", "api", argo),
      service("Deployment", "admin", argo),
      service("CronJob", "report", { replicas: null }),
      service("CronJob", "off", { replicas: null, schedule }),
      service("DaemonSet", "agent"),
    ])
    expect(pausable.map((s) => s.name)).toEqual(["web", "queue"])
    expect(scheduled).toEqual(["report"])
    expect(managed).toEqual([{ tool: "Argo CD", names: ["api", "admin"] }])
    expect(others).toEqual(["agent"])
  })
})
