import type { Browser, Locator, Page } from "@playwright/test"

import type { ApplyResponse, PlanResponse, Problem, WhoAmI } from "../../src/api/zeabur.ts"
import { expect } from "../fixtures.ts"
import { authenticator, enrol, signInAtZeaburIdentity } from "./identity.ts"

type Grant = { project: string; role: "developer" | "viewer" }

/** Enrols from `link` with a virtual passkey, signs in, and waits for Home. */
async function enrolAndSignIn(page: Page, link: string) {
  await authenticator(page)
  await enrol(page, link)
  await page.goto("/")
  await signInAtZeaburIdentity(page, new URL(link).origin)
  await expect(page.getByRole("heading", { level: 1, name: "Home" })).toBeVisible()
}

/** Enrols from an admin account's invitation (`zeabur-identityctl invite --admin`), signs in, and
 * sees the Cluster page's nodes: an admin account acts with full rights from the start. */
export async function signInAdmin(page: Page, link: string) {
  await enrolAndSignIn(page, link)
  await page.goto("/cluster")
  const servers = page.getByRole("region", { name: "Servers" })
  await expect(servers.getByRole("list", { name: "Servers" })).toBeVisible({ timeout: 30_000 })
}

/** Invites `username` with Zeabur's API from the page, as the interface does: plans the
 * invitation, applies its writes, then takes the link from the plan. */
export async function invite(page: Page, username: string, projects: Grant[]): Promise<string> {
  const answer = await page.evaluate(
    async (change) => {
      const post = async (path: string, body: unknown) => {
        const response = await fetch(`/api/v1/members/${path}`, {
          method: "POST",
          credentials: "same-origin",
          headers: { "content-type": "application/json", "zeabur-request": "1" },
          body: JSON.stringify(body),
        })
        return { status: response.status, body: (await response.json()) as Record<string, unknown> }
      }
      const plan = await post("plan", change)
      if (plan.status !== 200) return plan
      const applied = await post("apply", { change, writes: plan.body.writes })
      return applied.status === 200 ? { ...applied, body: plan.body } : applied
    },
    { op: "invite", username, projects },
  )
  expect(answer.status, JSON.stringify(answer.body)).toBe(200)
  const link = answer.body.link as { url: string; createdMember: boolean }
  expect(link.createdMember).toBe(true)
  return link.url
}

/** A plan, what an apply wrote, or a problem. */
type Answer = Partial<PlanResponse & ApplyResponse & Problem>

/** Plans `changes` in `project` and applies the plan, with Zeabur's API from the page. */
export async function planAndApply(page: Page, project: string, changes: unknown[]) {
  return page.evaluate(
    async ({ project, changes }) => {
      const post = async (path: string, body: unknown) => {
        const response = await fetch(`/api/v1/projects/${encodeURIComponent(project)}/${path}`, {
          method: "POST",
          credentials: "same-origin",
          headers: { "content-type": "application/json", "zeabur-request": "1" },
          body: JSON.stringify(body),
        })
        return { status: response.status, body: (await response.json()) as Answer }
      }
      const plan = await post("plan", { changes })
      if (plan.status !== 200) return { stage: "plan", ...plan }
      const writes = (plan.body.objects ?? []).map(({ target, write, fills, change }) => ({
        target,
        write,
        fills,
        change,
      }))
      return { stage: "apply", ...(await post("apply", { changes, writes })) }
    },
    { project, changes },
  )
}

/** A browser of the member's own: enrols from `link`, signs in, and checks who they are. */
export async function member(browser: Browser, link: string, username: string, zeabur: string) {
  const context = await browser.newContext({ baseURL: zeabur, locale: "en-US" })
  const page = await context.newPage()
  await enrolAndSignIn(page, link)
  const whoami = (await (await page.request.get("/api/v1/whoami")).json()) as WhoAmI
  expect(whoami.username).toBe(`zeabur:${username}`)
  expect(whoami.groups).not.toContain("zeabur:admins")
  return page
}

/** The newest toast titled `title`. */
export const toast = (page: Page, title: string) =>
  page
    .getByRole("region", { name: /^Notifications/ })
    .getByRole("listitem")
    .filter({ hasText: title })
    .first()

/** Presses `button` and applies its plan: a plan that asks shows its dialog titled `title`, and
 * the dialog's last button names the change. */
export async function applyWith(page: Page, button: Locator, title: string) {
  const planned = page.waitForResponse((response) =>
    /^\/api\/v1\/projects\/[^/]+\/plan$/.test(new URL(response.url()).pathname),
  )
  await button.click()
  const { decision } = (await (await planned).json()) as PlanResponse
  if (decision.answer === "ask") {
    const dialog = page.getByRole("dialog", { name: title })
    // A drawer's plan step loads first with only Close, so its Back (a dialog's Cancel) comes first.
    await expect(dialog.getByRole("button", { name: /^(Back|Cancel)$/ })).toBeVisible()
    await dialog.getByRole("button").last().click()
    await expect(dialog).toHaveCount(0)
  }
  await expect(toast(page, "Applied")).toBeVisible({ timeout: 30_000 })
}

/** Turns "Open to the internet" on, at the suggested domain or, without one, at `host`. */
export async function openToInternet(form: Locator, host: string) {
  const open = form.getByRole("switch", { name: "Open to the internet" })
  if (!(await open.isChecked())) await open.click()
  const domain = form.getByRole("textbox", { name: "Domain" })
  if ((await domain.inputValue()) === "") await domain.fill(host)
}

/** Deploys the form of `page`. A plan with something to decide is confirmed in its review. */
export async function deployForm(page: Page, action = "Deploy") {
  const form = page.url()
  await page.getByRole("main").getByRole("button", { name: action, exact: true }).click()
  const review = page.getByRole("dialog")
  await expect
    .poll(async () => page.url() !== form || (await review.isVisible()), { timeout: 60_000 })
    .toBe(true)
  if (page.url() === form) await review.getByRole("button").last().click()
}
