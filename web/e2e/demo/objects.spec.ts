import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures"

const editor = (page: Page, name: string) => page.getByRole("textbox", { name: `YAML of ${name}` })
const listed = (page: Page, service: string) =>
  page.getByRole("navigation", { name: `Objects of ${service}` })
const reviewButton = (page: Page) => page.getByRole("button", { name: "Review changes" })

async function openObject(page: Page, service: string, object: string) {
  await page.setViewportSize({ width: 1440, height: 1000 })
  await page.goto(`/projects/shop/objects?of=apps/Deployment/${service}&object=${object}`)
}

/** Types over the first `word` of the YAML. The word is found by its place on the screen: an element
 * is a whole line until the YAML has its colours, and a word after that. */
async function replace(page: Page, name: string, word: string, text: string) {
  await expect(editor(page, name)).toContainText(word)
  const place = await editor(page, name).evaluate((root, wanted) => {
    const nodes = document.createTreeWalker(root, NodeFilter.SHOW_TEXT)
    while (nodes.nextNode()) {
      const node = nodes.currentNode
      const start = node.textContent?.indexOf(wanted) ?? -1
      if (start < 0) continue
      node.parentElement?.scrollIntoView({ block: "center" })
      const range = document.createRange()
      range.setStart(node, start)
      range.setEnd(node, start + wanted.length)
      const { x, y, width, height } = range.getBoundingClientRect()
      return { x: x + width / 2, y: y + height / 2 }
    }
    throw new Error(`${wanted} is in no text of the editor`)
  }, word)
  await page.mouse.dblclick(place.x, place.y)
  await page.keyboard.type(text)
  await page.keyboard.press("Escape")
}

test("a service's objects are drawn from its domain to its replicas", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1000 })
  await page.goto("/projects/shop/objects")
  await page.locator("main").getByRole("link", { name: /^api/ }).click()
  await expect(page.getByRole("link", { name: /Ingress\/api/ }).first()).toBeVisible()
  await expect(page.getByRole("link", { name: /Deployment/ })).toBeVisible()
  // It names a Secret that is not in the project.
  await expect(page.locator("main")).toContainText("Secret/orders-app")
  await expect(page.locator("main")).toContainText("Doesn't exist")

  await page.getByRole("link", { name: /ConfigMap/ }).click()
  await expect(editor(page, "ConfigMap/shared-config")).toContainText("APP_URL")
  await expect(page.locator("main")).toContainText("Also used by web")
  await expect(page.locator("main")).toContainText("of Deployment/api")
})

test("a search finds the service that an object belongs to", async ({ page }) => {
  await page.goto("/projects/shop/objects")
  await page.getByRole("searchbox").last().fill("worker-flags")
  const main = page.locator("main")
  await expect(main.getByRole("link", { name: /worker/ }).first()).toBeVisible()
  await expect(main.getByRole("link", { name: /^api/ })).toHaveCount(0)
})

test("a wrong field is marked with the right one, and one click corrects it", async ({ page }) => {
  await openObject(page, "api", "apps/v1/deployments/api")
  await replace(page, "Deployment/api", "replicas", "replicsa")
  await expect(page.locator(".cm-line.cm-mark-fail")).toContainText("replicsa")
  await expect(page.locator("main")).toContainText("Did you mean replicas?")
  await expect(reviewButton(page)).toHaveCount(0)
  await page.getByRole("button", { name: "Change to replicas" }).click()
  await expect(page.locator(".cm-line.cm-mark-fail")).toHaveCount(0)
  await expect(page.getByRole("button", { name: "Discard" })).toHaveCount(0)
})

test("fields are suggested with what they are for", async ({ page }) => {
  await openObject(page, "api", "apps/v1/deployments/api")
  await editor(page, "Deployment/api").getByText("replicas", { exact: true }).first().click()
  await page.keyboard.press("End")
  await page.keyboard.press("Enter")
  await page.keyboard.type("minR")
  const option = page.getByRole("option", { name: /minReadySeconds/ })
  await expect(option).toBeVisible()
  await expect(page.locator(".cm-completionInfo")).toContainText("ready")
  await option.click()
  await expect(editor(page, "Deployment/api")).toContainText("minReadySeconds:")
  await page.getByRole("button", { name: "Discard" }).click()
  await expect(editor(page, "Deployment/api")).not.toContainText("minReadySeconds")
})

test("an error corrected just before going to another object stops no review", async ({ page }) => {
  await openObject(page, "api", "apps/v1/deployments/api")
  await replace(page, "Deployment/api", "replicas", "replicsa")
  await expect(page.locator("main")).toContainText("Did you mean replicas?")
  await replace(page, "Deployment/api", "replicsa", "minReadySeconds")
  await listed(page, "api")
    .getByRole("link", { name: /Service\/api/ })
    .click()
  await expect(editor(page, "Service/api")).toBeVisible()
  await expect(reviewButton(page)).toBeVisible()
})

test("the edits of several objects are reviewed together, line by line", async ({ page }) => {
  await openObject(page, "api", "core/v1/configmaps/shared-config")
  await replace(page, "ConfigMap/shared-config", "Taipei", "Tokyo")
  await listed(page, "api")
    .getByRole("link", { name: /Service\/api/ })
    .click()
  await expect(page.getByRole("button", { name: "Discard", exact: true })).toBeVisible()
  await editor(page, "Service/api").getByText("spec").first().click()
  await page.keyboard.press("End")
  await page.keyboard.press("Enter")
  await page.keyboard.type("sessionAffinity: ClientIP")
  await page.keyboard.press("Escape")
  await expect(listed(page, "api").getByText("Edited")).toHaveCount(2)
  await expect(page.getByRole("button", { name: "Discard all" })).toBeVisible()

  await reviewButton(page).click()
  const review = page.getByRole("dialog", { name: "Edit 2 objects" })
  await expect(review).toContainText("Asia/Tokyo")
  await expect(review).toContainText("sessionAffinity: ClientIP")
  await review.getByRole("button", { name: "Cancel" }).click()

  // Leaving would lose them.
  await page.getByRole("link", { name: "Settings", exact: true }).click()
  await page.getByRole("button", { name: "Stay" }).click()
  await expect(listed(page, "api").getByText("Edited")).toHaveCount(2)
})

test("an applied edit is not left to review again", async ({ page }) => {
  await openObject(page, "api", "core/v1/configmaps/shared-config")
  await replace(page, "ConfigMap/shared-config", "Taipei", "Tokyo")
  await reviewButton(page).click()
  await page
    .getByRole("dialog", { name: "Edit ConfigMap/shared-config" })
    .getByRole("button", { name: "Save YAML" })
    .click()
  await expect(page.getByText("Applied", { exact: true })).toBeVisible()
  await expect(reviewButton(page)).toHaveCount(0)
  await expect(editor(page, "ConfigMap/shared-config")).toContainText("Asia/Tokyo")
})

test("a replica is read-only and leads to what makes it", async ({ page }) => {
  await openObject(page, "api", "core/v1/pods/api-5f6b7-k2m4p")
  const main = page.locator("main")
  await expect(main).toContainText("Read-only")
  await main.getByRole("link", { name: "Go to Run settings" }).click()
  await expect(editor(page, "Deployment/api")).toContainText("kind: Deployment")
})

test("a phone lists the objects, and an object is chosen from a menu", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto("/projects/shop/objects?of=apps/Deployment/api")
  await page
    .getByRole("link", { name: /Service/ })
    .first()
    .click()
  await expect(editor(page, "Service/api")).toContainText("kind: Service")
  await page.getByRole("combobox", { name: "Objects of api" }).click()
  await page.getByRole("option", { name: /ConfigMap/ }).click()
  await expect(editor(page, "ConfigMap/shared-config")).toBeVisible()
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  )
  expect(overflow).toBe(0)
})
