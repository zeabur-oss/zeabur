import { describe, test, expect } from "bun:test"

import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import { createElement, type ReactElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import { unknownUsers } from "@/components/component-users"
import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { runReadHint } from "@/routes/service/task-runs"
import type { Problem as ProblemBody, Schemas } from "@/api/client"
import { Problem } from "@/components/problem"
import {
  BuildWarning,
  Refused,
  refusedAmong,
  refusedElsewhere,
  RefusedKinds,
  missingRights,
  UnreadList,
} from "@/components/refused"
import { inServiceTabs, pauseKinds, refusedPlaces, restartKinds } from "@/routes/project/data"
import { resourceOf } from "@/lib/status"

const kubernetes = { code: 403, reason: "Forbidden", message: "nodes is forbidden" }

function problem(kind: ProblemBody["kind"], fromCluster: boolean): ProblemBody {
  return {
    type: `/problems/${kind}`,
    title: "",
    status: 403,
    detail: "",
    fix: "",
    kind,
    summary: { key: `problem.summary.${kind}` },
    ...(fromCluster ? { kubernetes } : {}),
  }
}

function render(element: ReactElement): string {
  const client = new QueryClient()
  return renderToStaticMarkup(createElement(QueryClientProvider, { client }, element))
}

const unreadable = (resource: string): Schemas.Status => {
  const [kind = "", ...group] = resource.split(".")
  return {
    ...kubernetes,
    message: `${resource} is forbidden`,
    details: { kind, group: group.join(".") },
  }
}

test("an incomplete build read warns even without a service or run", () => {
  const failed = unreadable("buildruns.builder.zeabur.com")
  for (const code of [403, 422, 503]) {
    expect(render(createElement(BuildWarning, { errors: [{ ...failed, code }] }))).toContain(
      code === 403 ? "list buildruns.builder.zeabur.com" : "Open Deployments and refresh",
    )
  }
  expect(render(createElement(BuildWarning, { errors: [] }))).toBe("")
})

test("Pause needs schedules too, and neither bulk action needs pods or jobs", () => {
  const errors = ["pods", "statefulsets.apps", "cronjobs.batch", "jobs.batch"].map(unreadable)
  expect(refusedAmong(errors, restartKinds).map(resourceOf)).toEqual(["statefulsets.apps"])
  expect(refusedAmong(errors, pauseKinds).map(resourceOf)).toEqual([
    "statefulsets.apps",
    "cronjobs.batch",
  ])
})

describe("A refusal", () => {
  test("is a quiet line, while every other problem is an alert", () => {
    const html = render(createElement(Problem, { problem: problem("forbidden", true) }))
    expect(html).toMatch(/have permission to do this/)
    expect(html).not.toMatch(/role="alert"/)
    for (const body of [
      problem("unavailable", false),
      problem("internal", false),
      // Zeabur's own 403 is not a missing permission.
      problem("forbidden", false),
    ]) {
      const html = render(createElement(Problem, { problem: body }))
      expect(html).toMatch(/role="alert"/)
      expect(html).not.toMatch(/have permission to do this/)
    }
  })

  test("says who to ask", () => {
    const html = render(createElement(Refused, { refusal: "unreadable" }))
    expect(html).toMatch(/have permission to do this\. Ask a cluster administrator\./)
  })

  test("keeps its details folded until asked", () => {
    const body = { ...problem("forbidden", true), detail: "The cluster refused it." }
    const html = render(
      createElement(Refused, { refusal: body, what: "Opening a terminal" }, "a Role to apply"),
    )
    expect(html).toMatch(/Opening a terminal needs more permissions\./)
    expect(html).toMatch(/Details/)
    for (const folded of ["nodes is forbidden", "The cluster refused it.", "a Role to apply"])
      expect(!html.includes(folded), folded).toBeTruthy()
  })

  test("of kinds says which, in place", () => {
    const html = render(
      createElement(RefusedKinds, {
        errors: [unreadable("secrets"), unreadable("configmaps")],
      }),
    )
    expect(html).toMatch(/Viewing secrets and config files needs more permissions\./)
    expect(render(createElement(RefusedKinds, { errors: [] }))).toBe("")
  })

  test("keeps technical names out of the explanation even for an unfamiliar kind", () => {
    const errors = [
      "ingresses.networking.k8s.io",
      "httproutes.gateway.networking.k8s.io",
      "widgets.example.org",
    ].map(unreadable)
    const html = render(createElement(RefusedKinds, { errors }))
    expect(html).toContain("Viewing public domains and other data needs more permissions.")
    expect(html).not.toContain("widgets.example.org")
  })

  test("names the right that the refused request needs", () => {
    const denied = { verb: "get", group: "", resource: "persistentvolumes", name: "pv-web" }
    const refused = { ...unreadable("persistentvolumes"), denied }
    expect(missingRights([refused])).toStrictEqual(["get persistentvolumes"])
  })
})

test("in the place of a list, says why it was not read, whatever the reason", () => {
  const refused = render(createElement(UnreadList, { error: unreadable("backups.velero.io") }))
  expect(refused).toMatch(/Viewing backups needs more permissions\./)
  const failed = { code: 503, reason: "ServiceUnavailable", message: "etcd is away" }
  expect(render(createElement(UnreadList, { error: failed }))).toContain("data-unusable")
})

describe("A problem that is not a refusal", () => {
  const quota: ProblemBody = {
    ...problem("quota-exceeded", true),
    summary: { key: "problem.summary.quota-exceeded", params: { name: "web" } },
    why: {
      key: "problem.why.quota-exceeded",
      params: { quota: "compute", resource: "requests.cpu", hard: "4", used: "3500m" },
    },
    fixKey: { key: "problem.quotaExceeded.fix.scale", params: { quota: "compute" } },
    evidence: [
      {
        kind: "ResourceQuota",
        name: "compute",
        fieldPath: "status.used.requests.cpu",
        value: "3500m",
      },
    ],
  }

  test("says what happened, why and what to do", () => {
    const html = render(createElement(Problem, { problem: quota }))
    expect(html).toMatch(/role="alert"/)
    expect(html).toMatch(/The change to web would go over the project&#x27;s limit\./)
    expect(html).toMatch(/allows 4 of requests\.cpu, and 3500m is already used/)
    expect(html).toMatch(/What to do/)
  })

  test("folds its evidence and the raw answer", () => {
    const html = render(createElement(Problem, { problem: quota }))
    expect(html).toMatch(/Evidence/)
    expect(html).toMatch(/Raw error/)
    for (const folded of ["ResourceQuota/compute", "nodes is forbidden"])
      expect(!html.includes(folded), folded).toBeTruthy()
  })
})

describe("Unreadable kinds on the service page", () => {
  const kinds = Object.values(refusedPlaces).flat()

  test("each show in one place only", () => {
    expect(new Set(kinds).size).toBe(kinds.length)
  })

  test("show in their tab, and only the rest under the header", () => {
    const all = [...kinds, "leases.coordination.k8s.io"].map(unreadable)
    const variables = refusedAmong(all, refusedPlaces.config).map(resourceOf)
    expect(variables).toStrictEqual(["secrets", "configmaps"])
    const header = refusedElsewhere(all, inServiceTabs).map(resourceOf)
    expect(header).toStrictEqual([...refusedPlaces.services, "leases.coordination.k8s.io"])
    expect(!header.includes("secrets")).toBeTruthy()
    expect(!header.includes("httproutes.gateway.networking.k8s.io")).toBeTruthy()
  })
})

test("a refused node read is not a refused Service read", () => {
  const nodes = unreadable("nodes")
  expect(refusedAmong([nodes], refusedPlaces.endpoints)).toEqual([])
  expect(refusedAmong([nodes], refusedPlaces.nodes)).toEqual([nodes])
  expect(inServiceTabs).toContain("nodes")
})

test("a missing run list explains whether starting now would replace the active run", () => {
  const t = translator(en)
  expect(runReadHint(t, "replace", false)).toContain("stops")
  expect(runReadHint(t, "forbid", true)).toContain("list jobs.batch")
})

test("an incomplete disk lookup says what removing the component may cost", () => {
  const t = translator(en)
  expect(unknownUsers(t, "longhorn")).toContain("storage driver")
  expect(unknownUsers(t, "local-path-provisioner")).toContain("storage driver")
  expect(unknownUsers(t, "metrics-server")).not.toContain("storage driver")
})
