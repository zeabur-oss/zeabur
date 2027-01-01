import type { Page } from "@playwright/test"

import type { LogHistory, ProjectNamespace, ServiceMetrics } from "../../src/api/zeabur.ts"
import { expect, openReplicas, test } from "../fixtures.ts"
import { invite, member, planAndApply, signInAdmin } from "./members.ts"

// Roles per project: an admin invites a Developer of one project and a Viewer of another, and
// each sees what their role allows. scripts/e2e-browser.sh sets, besides ZEABUR_E2E_URL:
//
//   ZEABUR_E2E_ADMIN_LINK         an invitation `zeabur-identityctl invite --admin` printed for the
//                                admin account `e2e-admin`
//   ZEABUR_E2E_NAMESPACE          the Developer's project, with a running Deployment
//   ZEABUR_E2E_SECOND_NAMESPACE   the Viewer's project, with a running Deployment of the same name
//   ZEABUR_E2E_SERVICE            that Deployment (default talker)
//
// It deletes the users e2e-developer and e2e-viewer before each run, so Zeabur makes them anew.
const env = (name: string, fallback = "") => process.env[name] ?? fallback
const adminLink = env("ZEABUR_E2E_ADMIN_LINK")
const first = env("ZEABUR_E2E_NAMESPACE")
const second = env("ZEABUR_E2E_SECOND_NAMESPACE")
const service = env("ZEABUR_E2E_SERVICE", "talker")
const zeabur = env("ZEABUR_E2E_URL")
const servicePage = (project: string) =>
  `/projects/${encodeURIComponent(project)}/services/Deployment/${service}`

// A project card shows the project's display name, or its namespace when it has none.
const shownName = async (page: Page, project: string) => {
  const namespace = (await (
    await page.request.get(`/api/v1/projects/${encodeURIComponent(project)}/namespace`)
  ).json()) as ProjectNamespace
  return namespace.displayName ?? project
}

/** The code a list was not read with; undefined when it was. */
const refusal = (list: LogHistory["lines"] | ServiceMetrics["samples"]) =>
  "error" in list ? list.error.code : undefined

/** The status each action ends with, asked as the page does but past what it shows. An action on the
 * cluster is applied too: its plan only reads. */
const answers = (page: Page, project: string) =>
  page.evaluate(
    async ({ project, service }) => {
      const post = async (path: string, body?: unknown) => {
        const response = await fetch(`/api/v1/${path}`, {
          method: "POST",
          credentials: "same-origin",
          headers: { "content-type": "application/json", "zeabur-request": "1" },
          body: body === undefined ? undefined : JSON.stringify(body),
        })
        return { status: response.status, body: (await response.json()) as { writes?: unknown } }
      }
      const carriedOut = async (path: string, asked: unknown, apply: string, reviewed: object) => {
        const plan = await post(path, asked)
        if (plan.status !== 200) return plan.status
        return (await post(apply, { ...reviewed, writes: plan.body.writes })).status
      }
      const nodes = (await (await fetch("/api/v1/cluster/nodes")).json()) as {
        items: { name: string }[]
      }
      const invitation = { op: "invite", username: "e2e-uninvited", admin: true }
      const node = nodes.items[0]?.name ?? ""
      return {
        "reveal a secret": (await post(`projects/${project}/secrets/talker-secret/reveal`)).status,
        "scale a service": (
          await post(`projects/${project}/plan`, {
            changes: [
              { op: "scale", workload: { kind: "Deployment", name: service }, replicas: 2 },
            ],
          })
        ).status,
        "invite an admin": await carriedOut("members/plan", invitation, "members/apply", {
          change: invitation,
        }),
        "stop a node": await carriedOut(
          `cluster/nodes/${encodeURIComponent(node)}/maintenance/plan`,
          { action: "cordon" },
          "cluster/settings/apply",
          { setting: { type: "nodeMaintenance", node, action: "cordon" } },
        ),
      }
    },
    { project, service },
  )
/** What a member may do outside their projects. */
const none = {
  "reveal a secret": 403,
  "scale a service": 403,
  "invite an admin": 403,
  "stop a node": 403,
}

test.beforeAll(() => {
  if (!adminLink) throw new Error("ZEABUR_E2E_ADMIN_LINK is not set")
  if (!first) throw new Error("ZEABUR_E2E_NAMESPACE is not set")
  if (!second) throw new Error("ZEABUR_E2E_SECOND_NAMESPACE is not set")
})

test("an admin invites a Developer and a Viewer, who each get what their role allows", async ({
  page,
  browser,
}) => {
  test.setTimeout(300_000)
  let developerLink = ""
  let viewerLink = ""
  let developer: Page

  await test.step("the admin signs in", async () => {
    await signInAdmin(page, adminLink)
  })

  await test.step("the admin invites a Developer of one project and a Viewer of the other", async () => {
    developerLink = await invite(page, "e2e-developer", [{ project: first, role: "developer" }])
    viewerLink = await invite(page, "e2e-viewer", [{ project: second, role: "viewer" }])
  })

  await test.step("the Developer sees only their project and restarts a service in it", async () => {
    developer = await member(browser, developerLink, "e2e-developer", zeabur)
    await developer.goto("/projects")
    const main = developer.getByRole("main")
    await expect(
      main.getByText(await shownName(developer, first), { exact: true }).first(),
    ).toBeVisible({
      timeout: 30_000,
    })
    await expect(
      main.getByText(/^You don't have permission to view \d+ more projects?\.$/),
    ).toBeVisible()
    await expect(main.getByText(await shownName(developer, second), { exact: true })).toHaveCount(0)

    await developer.goto(servicePage(first))
    await expect(developer.getByRole("heading", { level: 1, name: service })).toBeVisible()
    await developer.getByRole("button", { name: "Restart", exact: true }).click()
    const dialog = developer.getByRole("dialog", { name: `Restart ${service}` })
    await dialog.getByRole("button", { name: "Restart", exact: true }).click()
    await expect(
      developer
        .getByRole("region", { name: /^Notifications/ })
        .getByRole("listitem")
        .filter({ hasText: "Applied" })
        .first(),
    ).toBeVisible({ timeout: 30_000 })

    await developer.goto(`/projects/${encodeURIComponent(second)}`)
    await expect(developer.getByText(`You don't have access to ${second}`)).toBeVisible({
      timeout: 30_000,
    })
    await expect(
      developer.getByText(
        "Ask a cluster administrator to assign you a role for this project on the Members page.",
      ),
    ).toBeVisible()
  })

  await test.step("the Developer names their project, but cannot change its labels", async () => {
    const name = `Shop ${Date.now()}`
    await developer.goto(`/projects/${encodeURIComponent(first)}/settings`)
    await developer.getByRole("button", { name: "Edit", exact: true }).click()
    const drawer = developer.getByRole("dialog", { name: "Name and description" })
    await drawer.getByRole("textbox", { name: "Name", exact: true }).fill(name)
    await drawer.getByRole("button", { name: "Save changes" }).click()
    await expect(drawer).toHaveCount(0, { timeout: 30_000 })
    const namespace = (await (
      await developer.request.get(`/api/v1/projects/${encodeURIComponent(first)}/namespace`)
    ).json()) as ProjectNamespace
    expect(namespace).toMatchObject({
      displayName: name,
      canChange: { allowed: true },
      canAdopt: { allowed: false, denied: true },
    })

    await developer.getByRole("button", { name: "Remove", exact: true }).click()
    const help = developer.getByRole("dialog", {
      name: `You don't have permission to change ${first}`,
    })
    await expect(help).toContainText("zeabur-manage")
    await help.getByRole("button", { name: "Close" }).click()

    // Past the interface, the cluster's admission policy refuses the label change in the plan's
    // dry run.
    const refused = await planAndApply(developer, first, [{ op: "unadopt" }])
    expect(refused.stage, JSON.stringify(refused.body)).toBe("plan")
    expect(refused.status).toBe(403)
    expect(refused.body.kind).toBe("policy-denied")
    expect(refused.body.why?.params?.policy).toBe("zeabur-project-namespace")

    // Developers can read logs in their project.
    const history = await developer.request.get(
      `/api/v1/projects/${encodeURIComponent(first)}/services/deployment/${service}/logs/history`,
    )
    expect([undefined, 404]).toContain(refusal(((await history.json()) as LogHistory).lines))

    // Usage is limited to this project.
    const usage = async (project: string) =>
      (await (
        await developer.request.get(
          `/api/v1/projects/${encodeURIComponent(project)}/services/deployment/${service}/metrics`,
        )
      ).json()) as ServiceMetrics
    const own = await usage(first)
    expect(own.source.via).toBe("project-member")
    expect([undefined, 404]).toContain(refusal(own.samples))
    const other = await usage(second)
    expect(other.samples).toMatchObject({
      error: { code: 403, details: { kind: "metrics.proxy.zeabur.com", name: second } },
    })

    expect(await answers(developer, first)).toEqual({
      ...none,
      "reveal a secret": 200,
      "scale a service": 200,
    })
    expect(await answers(developer, second)).toEqual(none)
    await developer.context().close()
  })

  await test.step("the Viewer sees their project's service, without what only a Developer may do", async () => {
    const viewer = await member(browser, viewerLink, "e2e-viewer", zeabur)
    await viewer.goto(servicePage(second))
    await expect(viewer.getByRole("heading", { level: 1, name: service })).toBeVisible({
      timeout: 30_000,
    })
    await expect(viewer.getByRole("tab", { name: "Overview" })).toBeVisible()
    await expect(viewer.getByRole("tab", { name: "Logs" })).toHaveCount(0)

    const namespace = (await (
      await viewer.request.get(`/api/v1/projects/${encodeURIComponent(second)}/namespace`)
    ).json()) as ProjectNamespace
    expect(namespace.readOnly).toBe(true)
    expect(namespace).toMatchObject({
      canChange: { allowed: false, denied: true },
      canReadLogs: { allowed: false, denied: true },
      canReadSecrets: { allowed: false, denied: true },
    })

    // The bar leaves out what a Viewer may not do.
    const header = viewer.locator("main header").first()
    const more = header.getByRole("button", { name: "More", exact: true })
    await expect(more).toBeVisible({ timeout: 30_000 })
    await expect(header.getByRole("button", { name: "Restart", exact: true })).toHaveCount(0)
    await more.click()
    await expect(viewer.getByRole("menuitem", { name: "YAML" })).toBeVisible()
    await expect(viewer.getByRole("menuitem", { name: /^(Delete|Rename)/ })).toHaveCount(0)
    await viewer.keyboard.press("Escape")

    // A replica's terminal is closed, and names the missing action and whom to ask.
    const reason = "You don't have permission to open a terminal here. Ask a project admin."
    const replicas = await openReplicas(viewer)
    const terminal = replicas.getByRole("button", { name: /^Terminal of / }).first()
    await expect(terminal).toBeDisabled()
    const closed = terminal.locator("xpath=ancestor::span[@tabindex='0'][1]")
    await expect(closed).toContainText(reason)
    await closed.hover()
    // Base UI's tooltip popup carries no tooltip role; it opens outside the app's root. The
    // replicas open there too, with the reason beside the button for a screen reader.
    const tip = viewer
      .locator("body > :not(#root)")
      .getByText(reason, { exact: true })
      .and(viewer.locator(":not(.sr-only)"))
    await expect(tip).toBeVisible()
    await viewer.mouse.move(0, 0)
    await expect(tip).toBeHidden()
    await viewer.keyboard.press("Escape")
    await expect(viewer.getByRole("region", { name: "Terminal" })).toHaveCount(0)

    await viewer.goto(`/projects/${encodeURIComponent(second)}`)
    const add = viewer.getByRole("main").getByRole("button", { name: "Create service" })
    await expect(add).toBeDisabled({ timeout: 30_000 })

    // Viewers cannot read project logs.
    const logHistory = async (project: string) =>
      (
        (await (
          await viewer.request.get(
            `/api/v1/projects/${encodeURIComponent(project)}/services/deployment/${service}/logs/history`,
          )
        ).json()) as LogHistory
      ).lines
    expect(refusal(await logHistory(second))).toBe(403)
    expect(refusal(await logHistory(first))).toBe(403)

    // Viewers read their project's usage, and change nothing in it.
    const samples = async (project: string) =>
      (
        (await (
          await viewer.request.get(
            `/api/v1/projects/${encodeURIComponent(project)}/services/deployment/${service}/metrics`,
          )
        ).json()) as ServiceMetrics
      ).samples
    expect([undefined, 404]).toContain(refusal(await samples(second)))
    expect(refusal(await samples(first))).toBe(403)
    expect(await answers(viewer, second)).toEqual(none)
    expect(await answers(viewer, first)).toEqual(none)

    await viewer.goto("/cluster")
    const usage = viewer.getByRole("region", { name: "Project usage" })
    await expect(
      usage.getByText("Viewing what each namespace uses needs more permissions."),
    ).toBeVisible({ timeout: 30_000 })
    await viewer
      .getByRole("button", { name: /^Cluster .*, signed in as / })
      .first()
      .click()
    await expect(viewer.getByRole("menuitem", { name: "Sign out" })).toBeVisible()
    await viewer.keyboard.press("Escape")
    await viewer.context().close()
  })
})
