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

import { ApiError, localProblem, type Problem, type Schemas } from "@/api/client"
import { capabilitiesQuery } from "@/api/queries/cluster"
import { componentPlanQuery } from "@/api/queries/components"
import { installs } from "@/model/installs"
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
      finishedAt: running ? undefined : 0,
    },
  ])

afterEach(() => installs.set([]))

function failedInstall(deployedOutside: boolean) {
  ended(
    componentPlan({
      progress: {
        component: "velero",
        action: "install",
        step: "velero/velero",
        verdict: "failed",
        cause: "imagePull",
        next: "check",
      },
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

const release: Schemas.ComponentRelease = {
  component: "velero",
  release: "velero",
  settingsVersion: null,
  inline: false,
  layer: {},
  catalog: {},
  patches: {},
  generated: [],
  write: false,
  problems: [],
}

describe("The drawer", () => {
  test("reopening a completed install leaves the key blank with no changes to save", () => {
    const key = "velero/velero-backup-key/key"
    const input: Schemas.TemplateInput = {
      name: "key",
      description: "Backup key",
      required: true,
      schema: { type: "string" },
      secret: { name: "velero-backup-key", key: "key" },
    }
    ended(
      componentPlan({
        done: true,
        forms: { velero: { inputs: [input], groups: [] } },
        secrets: [{ component: "velero", key, input: "key", state: "kept" }],
      }),
    )
    const values = { velero: { secrets: { [key]: "old-key" } } }
    installs.set(installs.get().map((job) => ({ ...job, values })))
    const html = render(capabilities({}))
    expect(html).toMatch(/<input[^>]*type="password"[^>]*value=""/)
    expect(html).not.toMatch(/old-key|Apply changes|Save changes/)
  })

  test("offers permissions once, in the warning or in the facts when installed", () => {
    ended(
      componentPlan({
        warnings: [{ type: "privileged", component: "velero", level: "privileged" }],
      }),
    )
    const fresh = render()
    expect(fresh).toContain("Needs more permissions")
    expect(fresh.match(/View permissions/g)).toHaveLength(1)
    expect(fresh).not.toContain(">Permissions<")
    expect(fresh).not.toContain("Reads project Secrets.")
    const installed = render(capabilities({}))
    expect(installed).not.toContain("Needs more permissions")
    expect(installed).toContain(">Permissions<")
    expect(installed.match(/View permissions/g)).toHaveLength(1)
  })

  test("shows a registry address among the facts only once it exists", () => {
    const registry = {
      ...release,
      component: "zeabur-builder",
      release: "zot",
      generated: ["service.clusterIP"],
    }
    ended(componentPlan({ releases: [registry] }))
    expect(render()).not.toContain("Registry address")
    ended(
      componentPlan({
        releases: [{ ...registry, layer: { service: { clusterIP: "10.43.0.7" } } }],
      }),
    )
    expect(render()).toMatch(/Registry address<\/dt>.*type-mono.*>10\.43\.0\.7</)
  })

  test("shows a blocked upgrade once, as a warning with the steps to follow", () => {
    const summary = { key: "problem.summary.veleroLocation" }
    const detail = "Move the location. See https://example.com/steps"
    const problem = { at: "configuration.backupStorageLocation", detail, summary }
    const step = {
      id: "velero",
      component: "velero",
      release: "velero",
      state: "failed" as const,
      writes: [],
      message: detail,
    }
    const progress = {
      component: "velero",
      action: "install" as const,
      verdict: "needsInput" as const,
      next: "changeSettings" as const,
    }
    const plan = componentPlan({
      releases: [{ ...release, problems: [problem] }],
      steps: [step],
      progress,
    })
    ended(plan)
    const error = new ApiError(422, { ...localProblem(422, detail), summary })
    installs.set(installs.get().map((job) => ({ ...job, error })))
    const html = render()
    expect(html.match(/this update would stop your backups/g)).toHaveLength(1)
    expect(html).toContain("bg-warn")
    expect(html).not.toContain("Fill in the")
    expect(html).toContain('href="https://oss.zeabur.com/docs/zeabur/upgrade/catalog-v4/#velero"')
    expect(html).not.toMatch(/role="alert"|example.com|text-destructive/)
    ended(plan, true)
    expect(render()).not.toContain("example.com")
    const missing = { at: "image", detail: "Required", summary: null }
    ended(componentPlan({ releases: [{ ...release, problems: [problem, missing] }], progress }))
    expect(render()).toContain("Fill in the")
    ended(
      componentPlan({
        releases: [
          {
            ...release,
            problems: [{ ...problem, summary: { key: "problem.summary.builderAgent" } }],
          },
        ],
      }),
    )
    expect(render()).toContain(
      'href="https://oss.zeabur.com/docs/zeabur/upgrade/catalog-v4/#zeabur-builder"',
    )
  })

  test("says why an install failed, what to check, and offers removal without a log when the installer never started", () => {
    const markup = failedInstall(false)
    expect(markup).toContain("The installer couldn&#x27;t pull its image")
    expect(markup).toContain("can reach the image registry")
    expect(markup).not.toContain("View logs")
    expect(markup).not.toContain("Install again")
    expect(markup).toContain("Remove")
  })

  test("says when someone deployed the component after the install failed", () => {
    expect(failedInstall(true)).toContain("deployed this component outside Zeabur")
  })

  test("keeps a single running step behind Details and says the drawer can close", () => {
    const waitsFor = { kind: "Job", namespace: "kube-system", name: "helm-install-velero" }
    ended(
      componentPlan({
        progress: {
          component: "velero",
          action: "install",
          step: "velero/velero",
          verdict: "running",
          next: "wait",
          waitsFor,
        },
        steps: [
          {
            id: "velero/velero",
            component: "velero",
            release: "velero",
            state: "waiting",
            waitsFor,
            writes: [],
          },
        ],
      }),
      true,
    )
    const markup = render()
    expect(markup).toContain("Installing")
    expect(markup).toContain("Details")
    expect(markup).not.toMatch(/kube-system|velero\/velero|>Steps</)
    expect(markup).toContain("You can close this")
    expect(markup).not.toContain("Remove")
  })

  test("names the change when an installed component is updated or reconfigured", () => {
    ended(
      componentPlan({ progress: { component: "velero", action: "install", verdict: "running" } }),
    )
    expect(render(capabilities({ upgrade: "behind-minor", tested: "2" }))).toContain("Updating")
    expect(render(capabilities({ outdated: true }))).toContain("Applying changes")
    ended(
      componentPlan({
        action: "remove",
        progress: { component: "velero", action: "remove", verdict: "failed" },
      }),
    )
    expect(render(capabilities({}))).toContain("Removal failed")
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

test("a current plan replaces the stopped install in the drawer", () => {
  ended(
    componentPlan({
      progress: { component: "velero", action: "install", verdict: "failed", next: "check" },
    }),
  )
  const client = new QueryClient()
  client.setQueryData(capabilitiesQuery.queryKey, capabilities({}))
  client.setQueryData(
    componentPlanQuery("velero", { action: "install", takeOver: [] }).queryKey,
    componentPlan({
      progress: { component: "velero", action: "install", verdict: "waiting", next: "wait" },
    }),
  )
  expect(draw(client)).toContain("Waiting for Velero to be ready")
})
