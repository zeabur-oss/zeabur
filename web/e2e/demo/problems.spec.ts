import type { Page } from "@playwright/test"

import type { PodSummary, Problem, ServiceStatus } from "../../src/api/zeabur.ts"
import { answer, change, hold, refuse, storesOf } from "../api.ts"
import { expect, openReplicas, pageBar, test } from "../fixtures.ts"
import crashing from "../server/crashing.json" with { type: "json" }

// States the demo does not reach on its own, stubbed through ../api.ts.
const namespace = "lab"
const service = "talker"
const project = `/projects/${encodeURIComponent(namespace)}`
const servicePage = `${project}/services/Deployment/${service}`

const quota: Problem = {
  type: "/problems/quota-exceeded",
  title: "The project's limit does not allow this",
  status: 403,
  detail: `deployments.apps "${service}" is forbidden: exceeded quota: compute`,
  fix: "Ask for less, free some of what the project uses, or ask a cluster administrator to raise the limit compute.",
  kind: "quota-exceeded",
  summary: { key: "problem.summary.quota-exceeded", params: { name: service } },
  why: {
    key: "problem.why.quota-exceeded",
    params: {
      quota: "compute",
      resource: "requests.cpu",
      hard: "4",
      used: "3500m",
    },
  },
  fixKey: {
    key: "problem.quotaExceeded.fix.scale",
    params: { quota: "compute", object: service },
  },
  evidence: [
    {
      kind: "ResourceQuota",
      name: "compute",
      fieldPath: "status.hard.requests.cpu",
      value: "4",
    },
    {
      kind: "ResourceQuota",
      name: "compute",
      fieldPath: "status.used.requests.cpu",
      value: "3500m",
    },
  ],
  kubernetes: {
    code: 403,
    reason: "Forbidden",
    message: `deployments.apps "${service}" is forbidden: exceeded quota: compute, requested: requests.cpu=1, used: requests.cpu=3500m, limited: requests.cpu=4`,
  },
}

const policy: Problem = {
  type: "/problems/policy-denied",
  title: "A policy in the cluster refused this",
  status: 403,
  detail:
    'admission webhook "require-labels.example.com" denied the request: label team is required',
  fix: "Change what it names, or ask whoever runs the policy.",
  kind: "policy-denied",
  summary: { key: "problem.summary.policy-denied", params: { name: service } },
  why: {
    key: "problem.why.policy-denied",
    params: {
      policy: "require-labels.example.com",
      message: "label team is required",
    },
  },
  fixKey: { key: "problem.policyDenied.fix.change" },
  kubernetes: {
    code: 400,
    reason: "BadRequest",
    message: "label team is required",
  },
}

async function planRestart(page: Page) {
  await page.goto(servicePage)
  await page.getByRole("button", { name: "Restart", exact: true }).click()
  return page.getByRole("dialog", { name: `Restart ${service}` })
}

// What the problem says, and what it folds, is in src/components/refused.test.ts.
test("a project's limit shows in the review, with its evidence and the raw answer on request", async ({
  page,
}) => {
  await refuse(page, "planProject", [namespace, { changes: [] }], quota)
  const dialog = await planRestart(page)
  const problem = dialog.getByRole("alert")
  await expect(problem).toContainText(`The change to ${service} would go over the project's limit.`)
  await problem.getByRole("button", { name: "Evidence" }).click()
  await expect(problem).toContainText("ResourceQuota/compute status.used.requests.cpu")
  await problem.getByRole("button", { name: "Raw error" }).click()
  await expect(problem).toContainText("exceeded quota: compute")
  await expect(
    problem.getByRole("link", { name: /What this kind of problem means/ }),
  ).toHaveAttribute("href", "/problems/quota-exceeded")
})

test("a policy's refusal quotes the policy's own words and offers no apply", async ({ page }) => {
  await refuse(page, "planProject", [namespace, { changes: [] }], policy)
  const dialog = await planRestart(page)
  const problem = dialog.getByRole("alert")
  await expect(problem).toContainText(`A policy in the cluster refused the change to ${service}.`)
  await expect(problem).toContainText("The policy require-labels.example.com answered:")
  await expect(problem.getByRole("blockquote")).toHaveText("label team is required")
  await expect(dialog.getByRole("button", { name: /^Restart/ })).toHaveCount(0)
  await expect(dialog.getByRole("button", { name: "Cancel" })).toBeEnabled()
})

test("a pod that runs again after a recent crash keeps the service failing, in plain words", async ({
  page,
}) => {
  const now = new Date("2026-10-26T09:00:00Z")
  await page.clock.setFixedTime(now)
  const finished = new Date(now.getTime() - 4 * 60_000).toISOString()
  // What the server sends for a Ready pod whose last run ended with an error, checked against
  // services.rs by its tests.
  const server = crashing as { status: ServiceStatus }
  const pod: Partial<PodSummary> = {
    ready: true,
    phase: "Running",
    reason: null,
    health: "fail",
    restarts: 5,
    containerStatuses: [
      {
        name: service,
        ready: true,
        restarts: 5,
        lastTermination: { exitCode: 1, reason: "Error", finishedAt: finished },
      },
    ],
  }
  await change(page, "getProject", [namespace], (body) => {
    const target = body.services.find((s) => s.kind === "Deployment" && s.name === service)
    const first = target?.pods[0]
    if (target && first) {
      target.status = server.status
      Object.assign(first, pod)
    }
    return body
  })
  await page.goto(servicePage)
  await expect(pageBar(page).getByRole("status")).toHaveText("Keeps crashing")
  const replicas = await openReplicas(page)
  await expect(
    replicas.getByText("Restarted 5 times, last 4 minutes ago after exit code 1"),
  ).toBeVisible()
})

test("project settings say who to ask where the hint says no", async ({ page }) => {
  await change(page, "getProjectNamespace", [namespace], (body) => ({
    ...body,
    adopted: true,
    canChange: { allowed: false, denied: true },
  }))
  await page.goto(`${project}/settings`)
  await expect(page.getByText("You can see these but not change them.")).toBeVisible()
})

test("each problem type has a page that explains its rule", async ({ page }) => {
  await page.goto("/problems/quota-exceeded")
  await expect(
    page.getByRole("heading", {
      level: 1,
      name: "This would go over the project's limit",
    }),
  ).toBeVisible()
  await expect(page.getByText(/A project can have limits on what all its services/)).toBeVisible()
  await expect(page.getByRole("link", { name: /Resource Quotas/ })).toHaveAttribute(
    "href",
    "https://kubernetes.io/docs/concepts/policy/resource-quotas/",
  )
  await page.goto("/problems/no-such-kind")
  await expect(page.getByText("This page doesn't exist")).toBeVisible()
  await expect(page).toHaveTitle("This page doesn't exist – Zeabur")
  await page.goto("/no-such-page")
  await expect(page).toHaveTitle("This page doesn't exist – Zeabur")
})

test("the project page shows its services while the suggestions are still being read", async ({
  page,
}) => {
  let release = () => {}
  const held = new Promise<void>((resolve) => (release = resolve))
  await hold(page, "listProjectGaps", [namespace], held)
  await page.goto(`${project}?view=list`)
  const services = page
    .getByRole("table", { name: "Services" })
    .or(page.getByRole("list", { name: "Services" }))
  await expect(services).toBeVisible()
  const suggestions = page.getByRole("link", { name: "View suggestions" })
  await expect(suggestions).toHaveCount(0)
  release()
  await expect(suggestions).toBeVisible()
})

test("a folder whose files cannot be counted can still be left undeleted", async ({ page }) => {
  const origin = (kind: string, name: string) => ({
    apiVersion: "seaweed.seaweedfs.com/v1",
    kind,
    name,
    namespace,
  })
  await storesOf(page, namespace, {
    module: "seaweedfs-operator",
    errors: [],
    items: [
      {
        name: "files",
        httpsOnly: false,
        provenance: {},
        buckets: [
          {
            name: "uploads",
            s3Name: "uploads",
            health: "ok",
            phase: "Ready",
            deletesContents: false,
            origin: origin("Bucket", "uploads"),
          },
        ],
        iam: [],
        keys: [],
        members: 1,
        claims: [],
        readers: [],
        gateway: { host: `files-s3.${namespace}.svc`, port: 8333 },
        object: {
          apiVersion: "seaweed.seaweedfs.com/v1",
          kind: "Seaweed",
          metadata: { name: "files", namespace },
          spec: { s3: { replicas: 1 } },
        },
        origin: origin("Seaweed", "files"),
        pods: [],
        ready: 0,
        status: { health: "idle", word: "unknown" },
        conditions: [],
      },
    ],
  })
  await answer(page, "listBucketObjects", [namespace, "files", "uploads"], {
    prefix: "",
    folders: ["docs/"],
    objects: [],
    limits: {
      count: 10_000,
      keys: 1000,
      preview: 1024 * 1024,
    },
  })
  await refuse(page, "countBucketObjects", [namespace, "files", "uploads"], {
    type: "/problems/unavailable",
    title: "The cluster cannot be reached",
    status: 503,
    detail: "The store's S3 gateway could not be reached.",
    kind: "unavailable",
    summary: { key: "problem.summary.unavailable" },
    fix: "Check that the cluster is running and that this machine can reach it.",
  })
  await page.goto(`${project}/object-storage/files?tab=files&bucket=uploads`)
  await page.getByRole("row", { name: "docs", exact: true }).click({ button: "right" })
  await page.getByRole("menuitem", { name: "Delete" }).click()
  const dialog = page.getByRole("dialog", { name: "Delete docs" })
  await expect(dialog.getByRole("button", { name: "Delete", exact: true })).toBeDisabled()
  await expect(dialog.getByRole("button", { name: "Cancel" })).toBeEnabled()
  await dialog.getByRole("button", { name: "Cancel" }).click()
  await expect(dialog).toHaveCount(0)
})

test("a store page names the list right it is missing", async ({ page }) => {
  const refusal = {
    code: 403,
    reason: "Forbidden",
    message: "buckets.seaweed.seaweedfs.com is forbidden",
    details: { kind: "buckets", group: "seaweed.seaweedfs.com" },
  }
  await storesOf(page, namespace, {
    module: "seaweedfs-operator",
    items: [],
    error: refusal,
    errors: [refusal],
  })
  await page.goto(`${project}/object-storage/files?tab=files&bucket=uploads`)
  await expect(page.getByText("Viewing buckets needs more permissions.")).toBeVisible()
})
