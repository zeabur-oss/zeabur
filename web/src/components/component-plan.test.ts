import { afterEach, describe, expect, mock, test } from "bun:test"

import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import { createElement, Fragment, type ReactElement, type ReactNode } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import { ApiError, type Problem } from "@/api/client"
import { capabilitiesQuery } from "@/api/queries"
import { installs } from "@/lib/installs"
import { componentPlan } from "@/test/fixtures"

// A dialog renders into a portal, which a server render leaves out: its body renders in place.
void mock.module("@/components/members/frame", () => ({
  Frame: ({ children, footer }: { children: ReactNode; footer: ReactNode }) =>
    createElement(Fragment, null, children, footer),
}))

const { OpenedPlan } = await import("@/components/component-installs")
const { ComponentPlan } = await import("@/components/component-plan")

const refusal = (detail: string, status = 403): ApiError =>
  new ApiError(status, {
    type: "/problems/conflict",
    title: detail,
    status,
    detail,
    fix: "",
    kind: status === 403 ? "forbidden" : "conflict",
    summary: { key: "problem.summary.conflict" },
  } as Problem)

/** A client whose `query` has already failed with `error`, and is not asked again. */
async function failed(queryKey: readonly unknown[], error: ApiError) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } })
  await client
    .query({ queryKey, queryFn: () => Promise.reject(error), retry: false, gcTime: Infinity })
    .catch(() => undefined)
  return client
}

const render = (client: QueryClient, element: ReactElement) =>
  renderToStaticMarkup(createElement(QueryClientProvider, { client }, element))

const removed = componentPlan({
  action: "remove",
  done: true,
  steps: [{ component: "velero", release: "velero", state: "ready", writes: [] }],
  leftovers: ["customresourcedefinition/backups.velero.io"],
})

afterEach(() => installs.set([]))

describe("A reopened removal", () => {
  test("shows the removal this tab applied, not the server's refusal to plan another", async () => {
    const values = {}
    installs.set([
      {
        id: "velero",
        name: "Velero",
        action: "remove",
        values,
        takeOver: [],
        plan: removed,
        running: false,
      },
    ])
    const client = await failed(
      ["component-plan", "velero", "remove", values, []],
      refusal("Zeabur did not install velero.", 409),
    )
    const markup = render(
      client,
      createElement(ComponentPlan, {
        id: "velero",
        name: "Velero",
        installed: false,
        onClose() {},
      }),
    )
    expect(markup).toMatch(/backups\.velero\.io/)
    expect(markup).not.toMatch(/Zeabur did not install velero/)
  })
})

describe("An opened component", () => {
  test("whose cluster components cannot be read says why", async () => {
    const client = await failed(
      capabilitiesQuery.queryKey,
      refusal("The cluster does not let you read the cluster's components."),
    )
    const opened = createElement(OpenedPlan, { id: "velero", onClose() {} })
    // The first render starts loading the lazy dialog; the second shows it.
    render(client, opened)
    await new Promise((resolve) => setTimeout(resolve, 0))
    const markup = render(client, opened)
    expect(markup).toMatch(/does not let you read/)
  })
})

test("a failed install shows its cause and workloads before the collapsed commands", () => {
  const failure = "Helm Job helm-install-velero failed: no Pod"
  const plan = componentPlan({
    steps: [
      {
        component: "velero",
        release: "velero",
        state: "failed",
        writes: [],
        chart: {
          job: { name: "helm-install-velero", namespace: "kube-system", failure },
          workloads: 2,
          readyWorkloads: 1,
          deployedOutside: false,
        },
      },
    ],
  })
  installs.set([
    {
      id: "velero",
      name: "Velero",
      action: "install",
      values: {},
      takeOver: [],
      plan,
      running: false,
    },
  ])
  const markup = render(
    new QueryClient(),
    createElement(ComponentPlan, {
      id: "velero",
      name: "Velero",
      installed: false,
      onClose() {},
    }),
  )
  expect(markup).toContain(failure)
  expect(markup).toMatch(
    /no Pod.*Workloads.*<details><summary[^>]*>Inspect Job with kubectl<\/summary>/s,
  )
  expect(markup).toContain("kubectl -n kube-system describe job helm-install-velero")
  expect(markup).toContain("kubectl -n kube-system get pods -l job-name=helm-install-velero")
})
