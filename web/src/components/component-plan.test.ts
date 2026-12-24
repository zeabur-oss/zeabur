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
  steps: [
    { id: "velero/velero", component: "velero", release: "velero", state: "ready", writes: [] },
  ],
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

function failedInstall(deployedOutside: boolean) {
  const failure = "imagePull"
  const plan = componentPlan({
    steps: [
      {
        id: "velero/velero",
        component: "velero",
        release: "velero",
        state: "failed",
        writes: [],
        chart: {
          job: { name: "helm-install-velero", namespace: "kube-system", failure },
          workloads: 2,
          readyWorkloads: 1,
          deployedOutside,
          release: { revision: 1, status: deployedOutside ? "deployed" : "failed" },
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
  return markup
}

test("a failed install shows the cause and links to troubleshooting without command recipes", () => {
  const markup = failedInstall(false)
  expect(markup).toContain("The installer could not pull its image")
  expect(markup).toContain("Workloads")
  expect(markup).toContain("/cluster/components/#troubleshoot-an-installation")
  expect(markup).toContain("Try again")
  expect(markup).not.toMatch(/kubectl|zeaburctl|<details|Flux or Argo CD/)
})

test("an external recovery keeps the failed install visible alongside the current release", () => {
  const markup = failedInstall(true)
  expect(markup).toContain("Deployed outside Zeabur")
  expect(markup).toContain("Incomplete")
  expect(markup).toContain("The installer could not pull its image")
  expect(markup).toContain("Workloads")
})

test("a step in progress names what it waits for", () => {
  installs.set([
    {
      id: "velero",
      name: "Velero",
      action: "install",
      values: {},
      takeOver: [],
      plan: componentPlan({
        steps: [
          {
            id: "velero/velero",
            component: "velero",
            release: "velero",
            state: "waiting",
            waitsFor: { kind: "Job", namespace: "kube-system", name: "helm-install-velero" },
            writes: [],
          },
        ],
      }),
      running: true,
    },
  ])
  const dialog = createElement(ComponentPlan, {
    id: "velero",
    name: "Velero",
    installed: false,
    onClose() {},
  })
  expect(render(new QueryClient(), dialog)).toContain("Waiting for Job helm-install-velero")
})
