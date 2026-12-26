import { afterEach, describe, expect, mock, test } from "bun:test"

import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterContextProvider,
} from "@tanstack/react-router"
import { createElement, Fragment, type ReactNode } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import { ApiError, type Problem, type Schemas } from "@/api/client"
import { capabilitiesQuery } from "@/api/queries"
import { installs } from "@/lib/installs"
import { componentPlan } from "@/test/fixtures"

// A drawer renders into a portal, which a server render leaves out: it renders in place here.
void mock.module("@zeabur-oss/design-system/components/drawer", () => ({
  Drawer: ({ children, footer }: { children: ReactNode; footer?: ReactNode }) =>
    createElement(Fragment, null, children, footer),
}))

const { ComponentDrawer } = await import("@/components/component-drawer")

const component: Schemas.Component = {
  id: "velero",
  displayName: "Velero",
  capability: "volume-backup",
  summary: { en: "Backs up projects." },
  security: { en: "Reads project Secrets." },
  license: "Apache-2.0",
  homepage: "https://velero.io",
  distributions: ["k3s"],
}

const capabilities = (installation?: Partial<Schemas.Installation>): Schemas.CapabilityList => ({
  catalogueCommit: "",
  items: [
    {
      name: "volume-backup",
      existing: Boolean(installation),
      evidence: [],
      components: [component],
      installations: installation
        ? [
            {
              component: "velero",
              displayName: "Velero",
              running: true,
              source: "zeabur",
              ...installation,
            },
          ]
        : [],
    },
  ],
})

const router = createRouter({
  routeTree: createRootRoute(),
  history: createMemoryHistory({ initialEntries: ["/"] }),
})

function draw(client: QueryClient) {
  const drawer = createElement(ComponentDrawer, { id: "velero", onClose() {} })
  return renderToStaticMarkup(
    createElement(
      QueryClientProvider,
      { client },
      createElement(RouterContextProvider, { router, children: drawer }),
    ),
  )
}

function render(list = capabilities()) {
  const client = new QueryClient()
  client.setQueryData(capabilitiesQuery.queryKey, list)
  return draw(client)
}

/** What this tab last did to Velero. */
const ended = (plan: Schemas.ComponentPlan, running = false) =>
  installs.set([
    {
      id: "velero",
      name: "Velero",
      action: plan.action,
      values: {},
      takeOver: [],
      plan,
      running,
    },
  ])

afterEach(() => installs.set([]))

function failedInstall(deployedOutside: boolean) {
  ended(
    componentPlan({
      steps: [
        {
          id: "velero/velero",
          component: "velero",
          release: "velero",
          state: "failed",
          writes: [],
          chart: {
            job: { name: "helm-install-velero", namespace: "kube-system", failure: "imagePull" },
            workloads: 2,
            readyWorkloads: 1,
            deployedOutside,
          },
        },
      ],
    }),
  )
  return render()
}

describe("The drawer", () => {
  test("shows what the component can access before install", () => {
    expect(render()).toContain("Reads project Secrets.")
  })

  test("says why an install failed, what to check, and offers the log, another try and removal", () => {
    const markup = failedInstall(false)
    expect(markup).toContain("The installer couldn&#x27;t pull its image")
    expect(markup).toContain("can reach the image registry")
    expect(markup).toContain("View logs")
    expect(markup).toContain("Install again")
    expect(markup).toContain("Remove")
  })

  test("says when someone deployed the component after the install failed", () => {
    expect(failedInstall(true)).toContain("Deployed outside Zeabur")
  })

  test("shows the steps of a running install and that it can be closed", () => {
    ended(
      componentPlan({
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
      true,
    )
    const markup = render()
    expect(markup).toContain("Installing velero")
    expect(markup).toContain("Steps")
    expect(markup).toContain("You can close this")
    expect(markup).not.toContain("Remove")
  })

  test("lists what a removal left", () => {
    ended(
      componentPlan({
        action: "remove",
        done: true,
        leftovers: ["customresourcedefinition/backups.velero.io"],
      }),
    )
    expect(render()).toContain("backups.velero.io")
  })

  test("leaves a component of K3s to K3s", () => {
    const markup = render(capabilities({ source: "k3s", packagedChart: "velero" }))
    expect(markup).toContain("Installed and updated by K3s")
    expect(markup).toContain("HelmChartConfig named velero")
    expect(markup).not.toMatch(/Remove|Other settings/)
  })

  test("says why the components of the cluster cannot be read", async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } })
    const error = new ApiError(403, {
      type: "/problems/forbidden",
      title: "Forbidden",
      status: 403,
      detail: "The cluster does not let you read the cluster's components.",
      fix: "",
      kind: "forbidden",
      summary: { key: "problem.summary.conflict" },
    } as Problem)
    await client
      .query({
        queryKey: capabilitiesQuery.queryKey,
        queryFn: () => Promise.reject(error),
        retry: false,
        gcTime: Infinity,
      })
      .catch(() => undefined)
    expect(draw(client)).toContain("does not let you read")
  })
})
