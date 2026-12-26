import type { Locator, Page } from "@playwright/test"

import { expect, test } from "../fixtures"

const editor = (page: Page, name: string) => page.getByRole("textbox", { name: `YAML of ${name}` })
const listed = (page: Page, service: string) =>
  page.getByRole("navigation", { name: `Objects of ${service}` })
const reviewButton = (page: Page) => page.getByRole("button", { name: "Review changes" })

async function openObject(page: Page, service: string, object: string) {
  await page.setViewportSize({ width: 1440, height: 1000 })
  await page.goto(`/projects/shop/objects?of=apps/Deployment/${service}&object=${object}`)
}

/** Selects the first `word`, and gives what is selected once the editor has drawn. */
const select = (yaml: Locator, word: string) =>
  yaml.evaluate(async (root, wanted) => {
    root.focus()
    const nodes = document.createTreeWalker(root, NodeFilter.SHOW_TEXT)
    while (nodes.nextNode()) {
      const node = nodes.currentNode
      const start = node.textContent?.indexOf(wanted) ?? -1
      if (start < 0) continue
      getSelection()?.setBaseAndExtent(node, start, node, start + wanted.length)
      break
    }
    for (let frame = 0; frame < 3; frame++) await new Promise(requestAnimationFrame)
    return String(getSelection())
  }, word)

/** Types over the first `word` of the YAML. The word is selected in its text: an element is a whole
 * line until the YAML has its colours, and a place on the screen moves while the page loads. */
async function replace(page: Page, name: string, word: string, text: string) {
  // It is read-only until the page knows that the person may change the object.
  await expect(editor(page, name)).toHaveAttribute("contenteditable", "true")
  await expect(editor(page, name)).toContainText(word)
  // An editor that draws before it hears of the selection puts its own back.
  await expect.poll(() => select(editor(page, name), word)).toBe(word)
  await page.keyboard.type(text)
  await page.keyboard.press("Escape")
  await expect(editor(page, name)).toContainText(text)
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

const edited = (page: Page) => listed(page, "api").getByText("Edited")
const goToObject = (page: Page, name: RegExp) =>
  listed(page, "api").getByRole("link", { name }).click()

/** Edits a Service and a ConfigMap of the service `api`; the ConfigMap stays open. */
async function editTwo(page: Page) {
  await openObject(page, "api", "core/v1/services/api")
  await replace(page, "Service/api", "8080", "8081")
  await goToObject(page, /ConfigMap\/shared-config/)
  await replace(page, "ConfigMap/shared-config", "Taipei", "Tokyo")
  await expect(edited(page)).toHaveCount(2)
}

test("a deleted object leaves no edit behind, and the others stay", async ({ page }) => {
  await editTwo(page)
  await page.locator("main").getByRole("button", { name: "More" }).click()
  await page.getByRole("menuitem", { name: "Delete" }).click()
  const deletion = page.getByRole("dialog", { name: "Delete ConfigMap shared-config" })
  await deletion.getByRole("textbox").fill("shared-config")
  await deletion.getByRole("button", { name: "Delete" }).click()
  await expect(page).not.toHaveURL(/object=/)
  await page
    .getByRole("main")
    .getByRole("link", { name: /^Private address/ })
    .click()
  await expect(edited(page)).toHaveCount(1)
  await reviewButton(page).click()
  await expect(page.getByRole("dialog", { name: "Edit Service/api" })).toBeVisible()
})

test("the edit of an object that someone else deleted can be discarded alone", async ({ page }) => {
  await editTwo(page)
  // The server's own answer for a ConfigMap that does not exist.
  await page.route("**/objects/core/v1/configmaps/shared-config*", (route) =>
    route.continue({ url: route.request().url().replace("shared-config", "gone") }),
  )
  await goToObject(page, /Service\/api/)
  await goToObject(page, /ConfigMap\/shared-config/)
  await page.getByRole("button", { name: "Discard edits to this object" }).click()
  await expect(edited(page)).toHaveCount(1)
  await expect(reviewButton(page)).toBeVisible()
})

test("an object opened by its kind has the same edit as in the list", async ({ page }) => {
  await openObject(page, "api", "core/v1/ConfigMap/shared-config")
  await replace(page, "ConfigMap/shared-config", "Taipei", "Tokyo")
  await expect(edited(page)).toHaveCount(1)
  await goToObject(page, /Service\/api/)
  await goToObject(page, /ConfigMap\/shared-config/)
  await expect(editor(page, "ConfigMap/shared-config")).toContainText("Asia/Tokyo")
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

test("an unread service is not gone, and an unrelated column error leaves its map", async ({
  page,
}) => {
  const main = page.getByRole("main")
  const at = "/projects/shop/objects?of=apps/Deployment/web"
  let failure: "list" | "discovery" | "columns" = "list"
  await page.route("**/api/v1/projects/shop/placement", async (route) => {
    const response = await route.fetch()
    const placement = await response.json()
    if (failure !== "columns") {
      placement.objects = []
      placement.relations = []
      placement.errors =
        failure === "discovery"
          ? [{ code: 503, reason: "ServiceUnavailable", message: "Discovery failed" }]
          : [
              {
                code: 403,
                reason: "Forbidden",
                message: "Cannot list workloads",
                details: { group: "apps", kind: "deployments" },
              },
            ]
    } else {
      placement.errors = [
        {
          code: 503,
          reason: "ServiceUnavailable",
          message: "No columns",
          details: { group: "example.org", kind: "widgets" },
        },
      ]
    }
    await route.fulfill({ response, json: placement })
  })
  await page.goto(at)
  await expect(main.getByText("Details", { exact: true })).toBeVisible()
  await expect(main).not.toContainText("no longer exists")
  await page.goto("/projects/shop/objects")
  await expect(main).toContainText("needs more permissions")
  await expect(main).not.toContainText("This project has no services yet")
  failure = "discovery"
  await page.goto("/projects/shop/objects?of=postgresql.cnpg.io/Cluster/orders")
  await expect(main).toContainText("Couldn't read some objects")
  await expect(main).not.toContainText("no longer exists")
  failure = "columns"
  await page.goto(at)
  await expect(main.getByRole("link", { name: /Deployment/ }).first()).toBeVisible()
})

test("objects with no service get a short service section unless the whole project is empty", async ({
  page,
}) => {
  const main = page.getByRole("main")
  const object = { group: "", kind: "ConfigMap", name: "notes" }
  const placed = {
    object,
    apiVersion: "v1",
    resource: "configmaps",
    roots: [],
    unplaced: { reason: { type: "notReferenced" }, tiedBy: [] },
  }
  let empty = false
  await page.route("**/api/v1/projects/shop/placement", (route) =>
    route.fulfill({
      json: {
        objects: empty ? [] : [placed],
        other: [],
        relations: [],
        columns: [],
        errors: [],
      },
    }),
  )
  await page.goto("/projects/shop/objects")
  await expect(main.getByRole("link", { name: /notes/ })).toBeVisible()
  const services = main.getByRole("region", { name: "Services", exact: true })
  await expect(services).toContainText("This project has no services yet")
  empty = true
  await page.reload()
  await expect(main).toContainText("This project has no services yet")
  await expect(services).toBeHidden()
})

test("an undecided or unavailable review still lets the person open Create", async ({ page }) => {
  const main = page.getByRole("main")
  const create = main.getByRole("link", { name: "Create", exact: true })
  let offline = false
  await page.route("**/api/v1/projects/shop/creatable", (route) =>
    route.fulfill(
      offline
        ? { status: 500, json: {} }
        : { json: { items: [{ kind: "Deployment", group: "apps", access: { allowed: false } }] } },
    ),
  )
  await page.goto("/projects/shop/objects")
  await expect(create).toBeVisible()
  offline = true
  await page.goto("/projects/shop/objects?view=kinds")
  await expect(create).toHaveAttribute("href", "/projects/shop/create/yaml")
})
