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
      main.getByText(/^You do not have permission to view \d+ more projects?\.$/),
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
      developer.getByText("An admin can give you a role in it on the Members page."),
    ).toBeVisible()
  })

  await test.step("the Developer names their project, but cannot change its labels", async () => {
    const name = `Shop ${Date.now()}`
    await developer.goto(`/projects/${encodeURIComponent(first)}/settings`)
    await developer.getByRole("textbox", { name: "Project name" }).fill(name)
    await developer.getByRole("button", { name: "Save details" }).click()
    const dialog = developer.getByRole("dialog", { name: `${first} details` })
    await dialog.getByRole("button", { name: "Save details", exact: true }).click()
    await expect(
      developer
        .getByRole("region", { name: /^Notifications/ })
        .getByRole("listitem")
        .filter({ hasText: "Applied" })
        .first(),
    ).toBeVisible({ timeout: 30_000 })
    const namespace = (await (
      await developer.request.get(`/api/v1/projects/${encodeURIComponent(first)}/namespace`)
    ).json()) as ProjectNamespace
    expect(namespace).toMatchObject({
      displayName: name,
      canChange: { allowed: true },
      canAdopt: { allowed: false, denied: true },
    })

    await developer.getByRole("button", { name: "Remove", exact: true }).click()
    const help = developer.getByRole("dialog", { name: `You can't change ${first}` })
    await expect(help).toContainText("zeabur-manage")
    await help.getByRole("button", { name: "Close" }).click()

    // Past the interface, the cluster's admission policy refuses the label change in the plan's
    // dry run.
    const refused = await planAndApply(developer, first, [{ op: "unadopt" }])
    expect(refused.stage, JSON.stringify(refused.body)).toBe("plan")
    expect(refused.status).toBe(403)
    expect(refused.body.kind).toBe("policy-denied")
    expect(refused.body.why?.params?.policy).toBe("zeabur-project-namespace")

    // Zeabur Proxy reads log history as the person: past its review in their project (without
    // a log store, nothing answers it there).
    const history = await developer.request.get(
      `/api/v1/projects/${encodeURIComponent(first)}/services/deployment/${service}/logs/history`,
    )
    expect([undefined, 503]).toContain(refusal(((await history.json()) as LogHistory).lines))

    // Usage history goes through Zeabur Proxy too, held to the person's own project.
    const usage = async (project: string) =>
      (await (
        await developer.request.get(
          `/api/v1/projects/${encodeURIComponent(project)}/services/deployment/${service}/metrics`,
        )
      ).json()) as ServiceMetrics
    const own = await usage(first)
    expect(own.source.via).toBe("zeabur-proxy")
    expect([undefined, 503]).toContain(refusal(own.samples))
    const other = await usage(second)
    expect(other.samples).toMatchObject({
      error: { code: 403, details: { kind: "metrics.proxy.zeabur.com", name: second } },
    })
    await developer.context().close()
  })

  await test.step("the Viewer sees their project's service, with what only a Developer may do closed", async () => {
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

    // Closed rather than missing, each naming the missing action and whom to ask.
    const header = viewer.locator("main header").first()
    for (const { place, name, action } of [
      { place: () => header, name: "Restart", action: "change services" },
      {
        place: () => openReplicas(viewer),
        name: /^Terminal of /,
        action: "open a terminal",
      },
    ]) {
      const reason = `You don't have permission to ${action} here. Ask a project admin.`
      // Base UI's tooltip popup carries no tooltip role; it opens outside the app's root.
      // The replicas open there too, with the reason beside the button for a screen reader.
      const tip = viewer
        .locator("body > :not(#root)")
        .getByText(reason, { exact: true })
        .and(viewer.locator(":not(.sr-only)"))
      const button = (await place()).getByRole("button", { name, exact: true }).first()
      await expect(button).toBeDisabled({ timeout: 30_000 })
      const closed = button.locator("xpath=ancestor::span[@tabindex='0'][1]")
      await expect(closed).toContainText(reason)
      await closed.hover()
      await expect(tip).toBeVisible()
      await viewer.mouse.move(0, 0)
      await expect(tip).toBeHidden()
    }
    await viewer.keyboard.press("Escape")
    await expect(viewer.getByRole("region", { name: "Terminal" })).toHaveCount(0)

    await header.getByRole("button", { name: "More" }).click()
    const remove = viewer.getByRole("menuitem", { name: /^Delete/ })
    await expect(remove).toHaveAttribute("aria-disabled", "true")
    await expect(remove).toContainText("Ask a project admin.")
    await viewer.keyboard.press("Escape")

    await viewer.goto(`/projects/${encodeURIComponent(second)}`)
    const add = viewer.getByRole("main").getByRole("button", { name: "Create service" })
    await expect(add).toBeDisabled({ timeout: 30_000 })

    // Zeabur Proxy reads log history as the person; a Viewer may read it in no project.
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

    await viewer.goto("/cluster")
    const usage = viewer.getByRole("region", { name: "Project usage" })
    await expect(usage.getByText("Seeing what each namespace uses needs more rights.")).toBeVisible(
      { timeout: 30_000 },
    )
    await viewer
      .getByRole("button", { name: /^Cluster .*, signed in as / })
      .first()
      .click()
    await expect(viewer.getByRole("menuitem", { name: "Sign out" })).toBeVisible()
    await viewer.keyboard.press("Escape")
    await viewer.context().close()
  })
})
