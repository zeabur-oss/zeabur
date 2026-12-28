import type { Locator, Page } from "@playwright/test"

import { change, projectDocument } from "../api"
import { expect, test } from "../fixtures"

const editor = (page: Page, name: string) => page.getByRole("textbox", { name: `YAML of ${name}` })
const listed = (page: Page, service: string) =>
  page.getByRole("navigation", { name: `Objects of ${service}` })
const reviewButton = (page: Page) => page.getByRole("button", { name: "Review changes" })

test("Other objects identifies a disk even when no Pod mounts it", async ({ page }) => {
  await page.goto("/projects/shop/objects")
  const nav = page.getByRole("navigation", { name: "Project sections" })
  const other = nav.getByRole("button", { name: /^Other objects/ })
  await other.click()
  await expect(nav.getByRole("link", { name: /old-uploads/ })).toContainText("Disk")
  await expect(other).not.toContainText(/unused/i)
})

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

test("a service opens on its run settings", async ({ page }) => {
  await page.goto("/projects/shop/objects")
  await page.locator("main").getByRole("link", { name: /^api/ }).click()
  await expect(editor(page, "Deployment/api")).toBeVisible()
  const list = listed(page, "api")
  await expect(list.getByRole("link", { name: /Domain.*api.shop.example.com/ })).toBeVisible()
  await expect(list.getByRole("link", { name: /Maintenance page/ })).toBeVisible()
  await expect(list.getByTitle("orders-app").first()).toContainText("Doesn't exist")
  await list.getByRole("link", { name: /shared-config/ }).click()
  await expect(editor(page, "ConfigMap/shared-config")).toContainText("APP_URL")
  await expect(page.locator("main")).toContainText("Also used by web")
  await expect(page.locator("main")).toContainText("Run settings api, linked through its")
})

test("the old map link opens the workload and keeps its service", async ({ page }) => {
  await page.goto("/projects/shop/objects?of=apps/Deployment/web")
  await expect(page).toHaveURL(
    (url) => url.searchParams.get("object") === "apps/v1/deployments/web",
  )
  await expect(editor(page, "Deployment/web")).toBeVisible()
  await expect(
    listed(page, "web").getByRole("link", { name: /status.shop.example.com/ }),
  ).toBeVisible()
  await expect(page.locator("main footer")).toContainText("spec.")
})

test("a viewer can read and copy YAML", async ({ page }) => {
  await change(page, "getProjectNamespace", ["shop"], (now) => ({ ...now, readOnly: true }))
  await page.goto("/projects/shop/objects?object=apps/v1/deployments/web")
  await expect(page).toHaveURL((url) => url.searchParams.get("of") === "apps/Deployment/web")
  await expect(page.locator("main footer")).toContainText("Ask a project admin")
  await expect(editor(page, "Deployment/web")).toHaveAttribute("aria-readonly", "true")
  await page.locator("main").getByRole("button", { name: "More" }).click()
  await expect(page.getByRole("menuitem", { name: /Copy YAML/ })).toBeVisible()
  await expect(page.getByRole("menuitem", { name: "Delete" })).toHaveCount(0)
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
  await expect(page.locator("main footer")).toContainText("replicsa isn't a field here")
  await expect(reviewButton(page)).toHaveCount(0)
  await expect(listed(page, "api").getByRole("link", { name: /Run settings/ })).toHaveText(
    /Has errors/,
  )
  await page.locator("main footer").getByRole("button", { name: "Change to replicas" }).click()
  await expect(page.locator(".cm-line.cm-mark-fail")).toHaveCount(0)
  await expect(page.getByRole("button", { name: "Discard" })).toHaveCount(0)
})

test("on a phone the correction stays below the last line", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto("/projects/shop/objects?object=apps/v1/deployments/web")
  await replace(page, "Deployment/web", "replicas", "replicsa")
  const bar = page.locator("main footer")
  const fix = bar.getByRole("button", { name: "Change to replicas" })
  await expect(fix).toBeVisible()
  const scroll = page.locator(".cm-scroller")
  await scroll.evaluate((node) => {
    node.scrollTop = node.scrollHeight
  })
  await expect.poll(() => scroll.evaluate((node) => node.scrollTop)).toBeGreaterThan(0)
  await expect(bar).toBeInViewport({ ratio: 1 })
  const code = await scroll.boundingBox()
  const footer = await bar.boundingBox()
  if (!code || !footer) throw new Error("The editor or the bar is missing")
  expect(code.y + code.height).toBeLessThanOrEqual(footer.y)
  await fix.click()
  await expect(bar).toContainText("spec.selector")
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
  await expect(page.locator("main footer")).toContainText("replicsa isn't a field here")
  await replace(page, "Deployment/api", "replicsa", "minReadySeconds")
  await listed(page, "api")
    .getByRole("link", { name: /Private address/ })
    .click()
  await expect(editor(page, "Service/api")).toBeVisible()
  await expect(reviewButton(page)).toBeVisible()
})

test("the edits of several objects are reviewed together, line by line", async ({ page }) => {
  await openObject(page, "api", "core/v1/configmaps/shared-config")
  await replace(page, "ConfigMap/shared-config", "Taipei", "Tokyo")
  await listed(page, "api")
    .getByRole("link", { name: /Private address/ })
    .click()
  await expect(page.getByRole("button", { name: "Discard", exact: true })).toBeVisible()
  await editor(page, "Service/api").getByText("spec").first().click()
  await page.keyboard.press("End")
  await page.keyboard.press("Enter")
  await page.keyboard.type("sessionAffinity: ClientIP")
  await page.keyboard.press("Escape")
  await expectBothEdited(page)
  await expect(page.getByRole("button", { name: "Discard all" })).toBeVisible()

  await reviewButton(page).click()
  const review = page.getByRole("dialog", { name: "Edit 2 objects" })
  await expect(review).toContainText("Asia/Tokyo")
  await expect(review).toContainText("sessionAffinity: ClientIP")
  await review.getByRole("button", { name: "Cancel" }).click()

  // Leaving would lose them.
  await page.getByRole("link", { name: "Settings", exact: true }).click()
  await page.getByRole("button", { name: "Stay" }).click()
  await expectBothEdited(page)
})

const edited = (page: Page, name: RegExp) =>
  listed(page, "api").getByRole("link", { name }).getByText("Edited")
async function expectBothEdited(page: Page) {
  await expect(edited(page, /Private address/)).toBeVisible()
  await expect(edited(page, /shared-config/)).toBeVisible()
}
const goToObject = (page: Page, name: RegExp) =>
  listed(page, "api").getByRole("link", { name }).click()

/** Edits a Service and a ConfigMap of the service `api`; the ConfigMap stays open. */
async function editTwo(page: Page) {
  await openObject(page, "api", "core/v1/services/api")
  await replace(page, "Service/api", "8080", "8081")
  await goToObject(page, /shared-config/)
  await replace(page, "ConfigMap/shared-config", "Taipei", "Tokyo")
  await expectBothEdited(page)
}

test("a deleted object leaves no edit behind, and the others stay", async ({ page }) => {
  await editTwo(page)
  await page.locator("main").getByRole("button", { name: "More" }).click()
  await page.getByRole("menuitem", { name: "Delete" }).click()
  const objects = async () =>
    (await projectDocument(page, "shop")).resources.map((r) => `${r.kind}/${r.name}`)
  const before = await objects()
  expect(before).toEqual(expect.arrayContaining(["ConfigMap/shared-config", "Service/api"]))
  const deletion = page.getByRole("dialog", { name: "Delete ConfigMap shared-config" })
  await deletion.getByRole("textbox").fill("shared-config")
  await deletion.getByRole("button", { name: "Delete" }).click()
  await expect.poll(objects).toEqual(before.filter((name) => name !== "ConfigMap/shared-config"))
  await expect(editor(page, "Deployment/api")).toBeVisible()
  await page
    .getByRole("main")
    .getByRole("link", { name: /^Private address/ })
    .click()
  await expect(edited(page, /Private address/)).toBeVisible()
  await reviewButton(page).click()
  await expect(page.getByRole("dialog", { name: "Edit Service/api" })).toBeVisible()
})

test("the edit of an object that someone else deleted can be discarded alone", async ({ page }) => {
  await editTwo(page)
  // The server's own answer for a ConfigMap that does not exist.
  await page.route("**/objects/core/v1/configmaps/shared-config*", (route) =>
    route.continue({ url: route.request().url().replace("shared-config", "gone") }),
  )
  await goToObject(page, /Private address/)
  await goToObject(page, /shared-config/)
  await page.getByRole("button", { name: "Discard edits to this object" }).click()
  await expect(edited(page, /Private address/)).toBeVisible()
  await expect(reviewButton(page)).toBeVisible()
})

test("an object opened by its kind has the same edit as in the list", async ({ page }) => {
  await openObject(page, "api", "core/v1/ConfigMap/shared-config")
  await replace(page, "ConfigMap/shared-config", "Taipei", "Tokyo")
  await expect(edited(page, /shared-config/)).toBeVisible()
  await goToObject(page, /Private address/)
  await goToObject(page, /shared-config/)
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
  await expect(editor(page, "Deployment/api")).toBeVisible()
  await page.getByRole("combobox", { name: "Objects of api" }).click()
  await page.getByRole("option", { name: /Private address/ }).click()
  await expect(editor(page, "Service/api")).toContainText("kind: Service")
  await page.getByRole("combobox", { name: "Objects of api" }).click()
  await page.getByRole("option", { name: /shared-config/ }).click()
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
  await expect(editor(page, "Deployment/web")).toBeVisible()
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
