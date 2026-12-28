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

const bar = (page: Page) => page.locator("[data-slot=draft-bar]")
const apply = (page: Page) => bar(page).getByRole("button", { name: "Apply", exact: true })
async function apiService(page: Page) {
  const response = await page.request.get("/api/v1/projects/shop")
  expect(response.ok()).toBe(true)
  const { services } = (await response.json()) as Schemas.ProjectDocument
  return services.find((s) => s.kind === "Deployment" && s.name === "api")
}

async function scale(page: Page) {
  const replicas = replicasOf(page)
  const more = String(Number(await replicas.inputValue()) + 1)
  await replicas.fill(more)
  const sent = page.waitForRequest(applies)
  await apply(page).click()
  await sent
  return more
}

test("Apply sends the plan once, keeps focus, and offers Undo in the bar", async ({ page }) => {
  const planning = gate()
  const writing = gate()
  const requests: Schemas.ApplyRequest[] = []
  const read: Schemas.PlanResponse[] = []
  await page.route(plans, async (route) => {
    const response = await route.fetch()
    read.push(await response.json())
    await planning.opened
    await route.fulfill({ response })
  })
  await page.route(applies, async (route) => {
    requests.push(route.request().postDataJSON())
    await writing.opened
    await route.continue()
  })
  await page.goto(settings)
  const replicas = replicasOf(page)
  const before = Number(await replicas.inputValue())
  await replicas.fill(String(before + 1))
  await apply(page).focus()
  await page.keyboard.press("Enter")
  const checking = bar(page).getByRole("button", { name: "Checking changes…" })
  await expect(checking).toBeFocused()
  await expect(checking).toBeDisabled()
  await page.keyboard.press("Enter")
  planning.open()
  const saving = bar(page).getByRole("button", { name: "Applying…" })
  await expect(saving).toBeFocused()
  await expect(saving).toBeDisabled()
  await page.keyboard.press("Enter")
  writing.open()
  await expect(bar(page)).toHaveRole("status")
  await expect(bar(page)).toContainText("Applied")
  await expect(bar(page).getByRole("button", { name: "Close" })).toBeFocused()
  await expect(page.locator("[data-sonner-toast]")).toHaveCount(0)
  expect(read).toHaveLength(1)
  expect(requests).toHaveLength(1)
  expect(requests[0]?.writes).toEqual(
    read[0]?.objects.map(({ target, write, fills, change }) => ({ target, write, fills, change })),
  )
  expect((await apiService(page))?.replicas?.desired).toBe(before + 1)
  await bar(page).getByRole("button", { name: "Undo" }).click()
  await expect(page.getByText("Undone", { exact: true })).toBeVisible()
  expect((await apiService(page))?.replicas?.desired).toBe(before)
})

test("applying from Details keeps focus in the bar as the actions change", async ({ page }) => {
  const writing = gate()
  await page.route(applies, async (route) => {
    await writing.opened
    await route.continue()
  })
  await page.goto(settings)
  const replicas = replicasOf(page)
  await replicas.fill(String(Number(await replicas.inputValue()) + 1))
  const details = bar(page).getByRole("button", { name: "Details" })
  await details.click()
  const dialog = page.getByRole("dialog", { name: "Save changes to api" })
  await dialog.getByRole("button", { name: "Cancel" }).click()
  await expect(details).toBeFocused()
  await details.click()
  await dialog.getByRole("button", { name: /^Scale to / }).click()
  await expect(bar(page).getByRole("button", { name: "Applying…" })).toBeFocused()
  writing.open()
  await expect(bar(page)).toContainText("Applied")
  await expect(bar(page).getByRole("button", { name: "Close" })).toBeFocused()
})

test("an interruption opens the plan already read and waits for confirmation", async ({ page }) => {
  const reads: Schemas.PlanResponse[] = []
  const writes: Schemas.ApplyRequest[] = []
  await page.route("**/projects/lab/plan", async (route) => {
    const response = await route.fetch()
    if (route.request().postDataJSON().changes[0].op === "env") reads.push(await response.json())
    await route.fulfill({ response })
  })
  await page.route("**/projects/lab/apply", async (route) => {
    writes.push(route.request().postDataJSON())
    await route.continue()
  })
  await page.goto("/projects/lab/services/Deployment/editor?tab=variables")
  const panel = page.getByRole("tabpanel", { name: "Variables" })
  await panel.getByRole("button", { name: "Add variable" }).first().click()
  await panel.getByRole("textbox", { name: "Name", exact: true }).fill("DRAFT_TEST")
  await panel.getByRole("textbox", { name: "Value of DRAFT_TEST" }).fill("1")
  await expect(bar(page)).toContainText("editor will be offline while the only replica is replaced")
  await apply(page).click()
  const dialog = page.getByRole("dialog", { name: "Save changes to editor" })
  await expect(dialog).toContainText("DRAFT_TEST")
  expect(reads[0]?.preview.rollouts[0]?.downtime).toBe(true)
  expect(writes).toHaveLength(0)
  const applied = page.waitForResponse("**/projects/lab/apply")
  await dialog.getByRole("button", { name: "Save variables" }).click()
  expect((await applied).ok()).toBe(true)
  expect(reads).toHaveLength(1)
  expect(writes).toHaveLength(1)
  expect(writes[0]?.writes).toEqual(
    reads[0]?.objects.map(({ target, write, fills, change }) => ({ target, write, fills, change })),
  )
  const project = (await (
    await page.request.get("/api/v1/projects/lab")
  ).json()) as Schemas.ProjectDocument
  expect(project.services.find((s) => s.name === "editor")?.containers[0]?.env).toContainEqual(
    expect.objectContaining({ name: "DRAFT_TEST", value: "1" }),
  )
})

test("a refused plan leaves the edits and its reason at Apply", async ({ page }) => {
  await page.clock.install()
  await page.goto(settings)
  const before = Number(await replicasOf(page).inputValue())
  await replicasOf(page).fill(String(before + 1))
  await page.route(
    plans,
    (route) =>
      route.fulfill({
        status: 403,
        json: {
          type: "/problems/forbidden",
          kind: "forbidden",
          status: 403,
          summary: { key: "problem.summary.forbidden" },
          title: "Forbidden",
          detail: "",
          fix: "",
        },
      }),
    { times: 1 },
  )
  await apply(page).click()
  await expect(bar(page)).toHaveRole("alert")
  await expect(bar(page)).toContainText("You don't have permission")
  await expect(replicasOf(page)).toHaveValue(String(before + 1))
  await expect(apply(page)).toBeEnabled()
  expect((await apiService(page))?.replicas?.desired).toBe(before)
  await apply(page).click()
  await expect(bar(page)).toContainText("Applied")
  expect((await apiService(page))?.replicas?.desired).toBe(before + 1)
  await page.clock.fastForward(11_000)
  await expect(bar(page)).toBeHidden()
})

// The demo accepts a new image but has no controller to start replicas.
async function replace(page: Page, end: "stuck" | "done") {
  const finish = gate()
  let read = false
  await page.route("**/services/deployment/api/rollout", async (route) => {
    const response = await route.fetch()
    const rollout = (await response.json()) as Schemas.RolloutProgress
    if (read) await finish.opened
    const status = read ? end : "progressing"
    read = true
    await route.fulfill({
      response,
      json: {
        ...rollout,
        status,
        desired: 3,
        revision: 2,
        updatedReady: status === "done" ? 3 : 1,
        old: status === "done" ? 0 : 2,
        message: {
          key: status === "stuck" ? "rollout.stuck.outOfMemory" : `rollout.${status}`,
          params: { name: "api" },
        },
      },
    })
  })
  await page.goto(settings)
  await page.getByRole("textbox", { name: "Version" }).fill("9.0.1")
  await expect(bar(page)).toContainText("stay online while replicas are replaced")
  await apply(page).click()
  await expect(bar(page)).toContainText("1 of 3 new replicas ready")
  expect((await apiService(page))?.image).toBe("ghcr.io/example/shop-api:9.0.1")
  return finish.open
}

test("a draft that removes the readiness check stops promising the service stays online", async ({
  page,
}) => {
  await page.goto(settings)
  await page.getByRole("textbox", { name: "Version" }).fill("9.0.1")
  await expect(bar(page)).toContainText("stay online while replicas are replaced")
  await page.getByRole("button", { name: "Edit Traffic check" }).click()
  const check = page.getByRole("dialog", { name: "Traffic check" })
  await check.getByRole("combobox", { name: "Check" }).click()
  await page.getByRole("option", { name: "None" }).click()
  await check.getByRole("button", { name: "Add to changes" }).click()
  await expect(bar(page)).toContainText("Some requests may fail while new replicas start.")
  await expect(bar(page)).not.toContainText("stay online")
})

test("a replacement reports readiness before Applied and a new edit replaces it", async ({
  page,
}) => {
  const finish = await replace(page, "done")
  finish()
  await expect(bar(page)).toContainText("Applied")
  await expect(page.locator("[data-sonner-toast]")).toHaveCount(0)
  await replicasOf(page).fill("4")
  await expect(apply(page)).toBeEnabled()
  await expect(bar(page)).not.toContainText("Applied")
})

test("a stuck replacement says why and leads to the service logs", async ({ page }) => {
  const finish = await replace(page, "stuck")
  finish()
  await expect(bar(page)).toHaveRole("alert")
  await expect(bar(page)).toContainText("a new replica runs out of memory")
  await bar(page).getByRole("button", { name: "View logs" }).click()
  await expect(page.getByRole("tabpanel", { name: "Logs" })).toBeVisible()
  await expect(bar(page)).toHaveRole("alert")
  await bar(page).getByRole("button", { name: "Close" }).click()
  await expect(bar(page)).toBeHidden()
  await expect(page.getByRole("tab", { name: "Logs" })).toBeFocused()
})

test("leaving during replacement needs no confirmation and restores the toast", async ({
  page,
}) => {
  const finish = await replace(page, "done")
  await page.getByRole("link", { name: "Projects", exact: true }).click()
  await expect(page).toHaveURL(/\/projects$/)
  await expect(page.locator("[data-sonner-toast]")).toContainText("Applied")
  finish()
})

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
  await expect.poll(async () => (await apiService(page))?.replicas?.desired).toBe(Number(more))
  await expect(apply(page)).toBeEnabled()

  await expect(name).toHaveValue("Storefront API")
  await expect(replicasOf(page)).toHaveValue(more)
  await page
    .locator("[data-slot=draft-bar]")
    .getByRole("button", { name: "Details", exact: true })
    .click()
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
  await page
    .locator("[data-slot=draft-bar]")
    .getByRole("button", { name: "Details", exact: true })
    .click()
  await page
    .getByRole("dialog")
    .getByRole("button", { name: /^Deploy/ })
    .click()
  await version.fill("9.0.2")
  open()
  await expect
    .poll(async () => (await apiService(page))?.image)
    .toBe("ghcr.io/example/shop-api:9.0.1")
  await expect(apply(page)).toBeEnabled()

  await expect(version).toHaveValue("9.0.2")
  await page
    .locator("[data-slot=draft-bar]")
    .getByRole("button", { name: "Details", exact: true })
    .click()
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
  await lost.getByRole("button", { name: "Review what's left" }).click()
  const again = page.getByRole("dialog")
  await expect(again).toContainText("Nothing is left to change.")
  await again.getByRole("button", { name: "Done", exact: true }).click()
  await expect(
    page.locator("[data-slot=draft-bar]").getByRole("button", { name: "Details", exact: true }),
  ).toBeHidden()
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
