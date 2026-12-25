// What the page keeps after an apply: edits made meanwhile, the change whose answer was lost, and
// the folder of a form the person has left.
import type { Page } from "@playwright/test"
import { strToU8, zipSync } from "fflate"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

const applies = "**/api/v1/projects/shop/apply"
const plans = "**/api/v1/projects/shop/plan"
const settings = "/projects/shop/services/Deployment/api?tab=settings"

/** The apply or plan that `open` lets through. */
function gate() {
  let open = () => {}
  const opened = new Promise<void>((resolve) => (open = resolve))
  return { opened, open }
}

/** The upload form opens only where images can be built, and the demo cluster has no builder. */
const canBuild = (page: Page) =>
  page.route("**/api/v1/cluster/capabilities", async (route) => {
    const response = await route.fetch()
    const body = (await response.json()) as Schemas.CapabilityList
    const items = body.items.map((c) => (c.name === "image-updates" ? { ...c, existing: true } : c))
    await route.fulfill({ response, json: { ...body, items } })
  })

const replicasOf = (page: Page) =>
  page.getByRole("region", { name: "Replicas and resources" }).getByRole("textbox", {
    name: "Replicas",
  })

async function scale(page: Page) {
  const replicas = replicasOf(page)
  const more = String(Number(await replicas.inputValue()) + 1)
  await replicas.fill(more)
  await page.getByRole("button", { name: "Review changes", exact: true }).click()
  const plan = page.getByRole("dialog", { name: "Save changes to api" })
  await plan.getByRole("button", { name: /^Scale to / }).click()
  return more
}

test("an edit made while the changes before it are applied stays", async ({ page }) => {
  const { opened, open } = gate()
  await page.route(applies, async (route) => {
    await opened
    await route.continue()
  })
  await page.goto(settings)
  const more = await scale(page)
  const name = page.getByRole("textbox", { name: "Display name" })
  await name.fill("Storefront API")
  open()
  await expect(page.getByText("Applied", { exact: true })).toBeVisible()

  await expect(name).toHaveValue("Storefront API")
  await expect(replicasOf(page)).toHaveValue(more)
  await page.getByRole("button", { name: "Review changes", exact: true }).click()
  const next = page.getByRole("dialog", { name: "Save changes to api" })
  await expect(next).toContainText("Storefront API")
  await expect(next).not.toContainText("replicas")
})

test("an image typed while another one is applied is planned from the one that runs", async ({
  page,
}) => {
  const { opened, open } = gate()
  await page.route(applies, async (route) => {
    await opened
    await route.continue()
  })
  await page.goto(settings)
  const version = page.getByRole("textbox", { name: "Version" })
  await version.fill("9.0.1")
  await page.getByRole("button", { name: "Review changes", exact: true }).click()
  await page
    .getByRole("dialog")
    .getByRole("button", { name: /^Deploy/ })
    .click()
  await version.fill("9.0.2")
  open()
  await expect(page.getByText("Applied", { exact: true })).toBeVisible()

  await expect(version).toHaveValue("9.0.2")
  await page.getByRole("button", { name: "Review changes", exact: true }).click()
  await expect(page.getByRole("dialog")).toContainText(/9\.0\.1.*9\.0\.2/s)
})

test("a change whose answer was lost is said to be unknown until a new plan tells", async ({
  page,
}) => {
  await page.route(applies, async (route) => {
    await route.fetch()
    await route.abort("connectionreset")
  })
  await page.goto(settings)
  const more = await scale(page)
  const lost = page.getByRole("dialog", { name: "Can't tell if applied: Save changes to api" })
  await expect(lost).toContainText("may or may not be applied")

  // The new plan finds the change made, and the page learns that its edit is saved.
  await lost.getByRole("button", { name: "Review what is left" }).click()
  const again = page.getByRole("dialog")
  await expect(again).toContainText("Nothing is left to change.")
  await again.getByRole("button", { name: "Done", exact: true }).click()
  await expect(page.getByRole("button", { name: "Review changes", exact: true })).toBeHidden()
  await expect(replicasOf(page)).toHaveValue(more)
})

test("the folder goes up when its plan is confirmed after the person left the form", async ({
  page,
}) => {
  await canBuild(page)
  const { opened, open } = gate()
  let request = ""
  await page.route(plans, async (route) => {
    const asked = route.request().postDataJSON() as Schemas.ProjectPlanRequest
    request = /"request":"(\w+)"/.exec(JSON.stringify(asked))?.[1] ?? request
    const response = await route.fetch()
    const plan = (await response.json()) as Schemas.PlanResponse
    await opened
    await route.fulfill({
      response,
      json: { ...plan, risk: { level: "high", reasons: plan.risk.reasons } },
    })
  })
  // The demo cluster has no Zeabur Builder to answer the request for a token.
  await page.route("**/api/v1/projects/shop/builds", async (route) => {
    const response = await route.fetch()
    const body = (await response.json()) as Schemas.ProjectBuilds
    const builds = body.builds.map((b) =>
      b.name === "left" ? { ...b, uploadRequest: request } : b,
    )
    await route.fulfill({ response, json: { ...body, builds } })
  })
  const sent = page.waitForRequest(
    (r) => r.method() === "POST" && new URL(r.url()).pathname.endsWith("/builds/left/source"),
  )

  await page.goto("/projects/shop/create/upload")
  const form = page.getByRole("main")
  await form.locator("input[type=file]:not([webkitdirectory])").setInputFiles({
    name: "left.zip",
    mimeType: "application/zip",
    buffer: Buffer.from(zipSync({ Dockerfile: strToU8("FROM scratch\nEXPOSE 80\n") })),
  })
  await expect(form).toContainText("1 file")
  await form.getByRole("textbox", { name: "Name", exact: true }).fill("left")
  await form.getByRole("textbox", { name: "Port", exact: true }).fill("80")
  const planned = page.waitForRequest(plans)
  await form.getByRole("button", { name: "Deploy", exact: true }).click()
  await planned
  await page
    .getByRole("navigation", { name: "Project" })
    .getByRole("link", { name: "Overview" })
    .click()
  await expect(page.getByRole("heading", { level: 1, name: "shop" })).toBeVisible()
  open()
  const review = page.getByRole("dialog", { name: /left/ })
  await review.getByRole("button", { name: "Create", exact: true }).click()
  await sent
  await expect(page).toHaveURL(/\/projects\/shop$/)
})

test("the archive chosen last is the one the form keeps, however long an earlier one takes", async ({
  page,
}) => {
  await canBuild(page)
  await page.goto("/projects/shop/create/upload")
  const form = page.getByRole("main")
  const slow = zipSync({ "a.txt": strToU8("a"), "b.txt": strToU8("b") })
  const quick = zipSync({ "c.txt": strToU8("c") })
  // `slow.zip` can be read only once the page gets `read-slow`.
  await form.getByRole("group", { name: "Folder to upload" }).evaluate(
    (zone, archives) => {
      for (const [name, bytes] of archives) {
        const file = new File([new Uint8Array(bytes)], name)
        const entry = {
          name,
          isFile: true,
          isDirectory: false,
          file: (read: (file: File) => void) =>
            name === "slow.zip"
              ? window.addEventListener("read-slow", () => read(file))
              : read(file),
        }
        const drop = new Event("drop", { bubbles: true, cancelable: true })
        const dataTransfer = { items: [{ webkitGetAsEntry: () => entry }] }
        zone.dispatchEvent(Object.assign(drop, { dataTransfer }))
      }
    },
    [
      ["slow.zip", [...slow]],
      ["quick.zip", [...quick]],
    ] satisfies [string, number[]][],
  )
  await expect(form).toContainText("1 file")
  await page.evaluate(async () => {
    window.dispatchEvent(new Event("read-slow"))
    await new Promise((resolve) => setTimeout(resolve, 500))
  })
  await expect(form).toContainText("1 file")
  await expect(form).not.toContainText("2 files")
})
