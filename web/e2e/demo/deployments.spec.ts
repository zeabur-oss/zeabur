import type { Page } from "@playwright/test"
import type {
  ProjectBuilds,
  ProjectDocument,
  Service,
  WorkloadReleaseList,
} from "../../src/api/zeabur.ts"
import { change, projectDocument } from "../api"
import { expect, openMore, test } from "../fixtures"

test("a deployment is named by its change, and Compare lists the settings that differ", async ({
  page,
}) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=deployments")
  const rows = page.getByRole("region", { name: "Deployments" }).getByRole("listitem")
  await expect(rows.nth(0)).toContainText("Image updated")
  await expect(rows.nth(1)).toContainText("2 variables changed, health check changed")
  await expect(rows.nth(2)).toContainText("First deployment")
  await expect(rows.nth(0)).toContainText("in use")
  await expect(rows.nth(0).getByRole("button")).toHaveCount(0)

  await rows.nth(2).getByRole("button", { name: "Compare" }).click()
  await expect(rows.nth(2).getByRole("row", { name: /^Variable NODE_ENV/ })).toContainText(
    "Not setproduction",
  )
  await expect(rows.nth(2).getByRole("row", { name: /^Image/ })).toContainText("1.4.1")
  await rows.nth(2).getByRole("button", { name: "View YAML diff" }).click()
  await expect(rows.nth(2)).toContainText("containerPort: 3000")

  await rows.nth(1).getByRole("button", { name: "Roll back to this version" }).click()
  const image = async () =>
    (await projectDocument(page, "shop")).services.find((s) => s.name === "web")?.containers[0]
      .image
  expect(await image()).toBe("ghcr.io/example/shop-web:1.4.2")
  const review = page.getByRole("dialog", { name: "Roll back web to #2" })
  await review.getByRole("button", { name: "Roll back to revision 2" }).click()
  await expect.poll(image).toBe("ghcr.io/example/shop-web:1.4.1")
})

test("nothing is compared while no release is known to run", async ({ page }) => {
  await page.route("**/services/deployment/web/releases", async (route) => {
    const response = await route.fetch()
    const list = (await response.json()) as WorkloadReleaseList
    const items = list.items.map((release) => ({ ...release, current: false, differences: [] }))
    await route.fulfill({ response, json: { ...list, items } })
  })
  await page.goto("/projects/shop/services/Deployment/web?tab=deployments")
  const rows = page.getByRole("region", { name: "Deployments" }).getByRole("listitem")
  await expect(rows.first().getByRole("button", { name: /^Roll back/ })).toBeVisible()
  await expect(rows.getByRole("button", { name: "Compare" })).toHaveCount(0)
})

const docs = "/projects/blog/services/Deployment/docs"

test("elapsed time advances while reading the build", async ({ page }) => {
  await page.goto(docs + "?tab=deployments")
  const took = page.getByText(/took [0-9]/).first()
  const first = (await took.innerText()).match(/took .+/)?.[0]
  if (!first) throw new Error("Missing duration")
  await expect(took).not.toContainText(first)
})

test("a reader can stay on an earlier line while the build continues", async ({ page }) => {
  let extra = ""
  await change(page, "getBuildRunPhases", ["blog", "docs-x7k2p"], (body) => {
    const phase = body.phases.find((p) => p.name === "build")
    if (!phase) throw new Error("Missing build phase")
    phase.lines = Array.from({ length: 80 }, (_, i) => "output " + i)
    if (extra) phase.lines.push(extra)
    return body
  })
  await page.goto(docs + "?tab=deployments")
  const line = page.getByText("output 2", { exact: true })
  await expect(line).toBeAttached()
  await line.scrollIntoViewIfNeeded()
  await expect(line).toBeInViewport()
  extra = "more output"
  await expect(page.getByText(extra, { exact: true })).toBeAttached()
  await expect(line).toBeInViewport({ timeout: 1500 })
})

test("a missing model key is a setup problem", async ({ page }) => {
  await change(page, "getProjectBuilds", ["blog"], (data) => {
    if ("items" in data.runs)
      for (const run of data.runs.items) {
        run.phase = "Pending"
        run.reason = "ModelKeyMissing"
        run.message = "Model credential is missing"
      }
    return data
  })
  await page.goto(docs + "?tab=deployments")
  await expect(page.getByText("This project has no key for the AI provider.")).toBeVisible()
})

test.describe("the agent stops", () => {
  test.use({ demoEnv: { ZEABUR_DEMO_BUILD_AGENT: "stopped" } })
  test("settings and the run give the same analysis error", async ({ page }) => {
    const message = "No app found in site. Set the root directory to the folder that holds the app."
    await page.goto(docs + "?tab=deployments")
    await expect(page.getByText(message, { exact: true })).toBeVisible()
    await page.goto(docs + "?tab=settings")
    await expect(page.locator("#build")).toContainText(message)
  })
})
const url = "/projects/analytics/services/Deployment/geoip"

async function geoip(page: Page, edit: (service: Service, builds: ProjectBuilds) => void) {
  const path = "/api/v1/projects/analytics"
  const project = (await (await page.request.get(path)).json()) as ProjectDocument
  const builds = (await (await page.request.get(path + "/builds")).json()) as ProjectBuilds
  const service = project.services.find((s) => s.name === "geoip")
  if (!service) throw new Error("Missing geoip")
  edit(service, builds)
  await page.route("**" + path, (route) => route.fulfill({ json: project }))
  await page.route("**" + path + "/builds", (route) => route.fulfill({ json: builds }))
}

test("an empty archive offers upload and no rebuild of the selected source", async ({ page }) => {
  await geoip(page, (service, data) => {
    const build = data.builds.find((b) => b.name === "geoip-country")
    if (!service.buildSources?.geoip || !build) throw new Error("Missing source")
    service.buildSources.geoip.build = build.name
    build.archive = true
    build.awaitingUpload = true
    build.currentRun = null
    data.runs = { items: [] }
  })
  await page.goto(url + "?tab=deployments")
  await expect(page.getByRole("button", { name: "Upload a folder" })).toBeVisible()
  await expect((await openMore(page)).getByRole("menuitem", { name: "Build again" })).toBeHidden()
})

test("a source can be built again without the cache", async ({ page }) => {
  await geoip(page, (service) => {
    if (!service.buildSources?.geoip) throw new Error("Missing source")
    service.buildSources.geoip.build = "geoip-city"
  })
  await page.goto(url + "?tab=deployments")
  await page.getByRole("button", { name: "More build actions" }).click()
  const planned = page.waitForRequest("**/api/v1/projects/analytics/plan")
  await page.getByRole("menuitem", { name: "Build again without the cache" }).click()
  expect((await planned).postDataJSON().changes).toEqual([
    { op: "rebuild", build: "geoip-city", cachePolicy: "Ignore" },
  ])
  await expect(page.getByRole("dialog")).toContainText("without the cache, so it takes longer")
})

test("a source can be chosen before the first run", async ({ page }) => {
  await geoip(page, (_, builds) => {
    builds.runs = { items: [] }
  })
  await page.goto(url + "?tab=deployments")
  await page.getByRole("button", { name: "Choose source", exact: true }).click()
  await expect(page.getByRole("dialog")).toContainText("Not built yet")
})

test("unread runs are missing from the choice and recent activity", async ({ page }) => {
  await geoip(page, (_, builds) => {
    builds.runs = {
      error: {
        code: 403,
        reason: "Forbidden",
        message: "Forbidden",
        details: { group: "builder.zeabur.com", kind: "buildruns" },
      },
    }
  })
  await page.goto(url)
  await expect(page.locator("#recent")).toContainText("list buildruns.builder.zeabur.com")
  await (await openMore(page)).getByRole("menuitem", { name: "Build again" }).click()
  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText("list buildruns.builder.zeabur.com")
  await expect(dialog).not.toContainText("Not built yet")
})

test("a release keeps its commit when the source changes", async ({ page }) => {
  const repository = "ghcr.io/example/analytics-geoip"
  const digest = "sha256:" + "a".repeat(64)
  const image = repository + ":city@" + digest
  await geoip(page, (service, data) => {
    if (!service.buildSources?.geoip || !("items" in data.runs)) throw new Error("Missing builds")
    service.buildSources.geoip.build = "geoip-country"
    const city = data.runs.items.find((r) => r.build === "geoip-city")
    if (!city) throw new Error("Missing city run")
    city.digest = digest
    city.revision = "abcdef0123456789"
  })
  await page.route("**/services/deployment/geoip/releases", (route) =>
    route.fulfill({
      json: {
        repositories: { [image]: repository },
        items: [
          {
            name: "old",
            revision: 1,
            current: true,
            createdAt: "2026-10-26T08:00:00Z",
            images: [image],
            changed: [{ key: "release.changed.first" }],
            pods: { ready: 1, total: 1 },
            template: {},
            templateYaml: "",
          },
        ],
      } satisfies WorkloadReleaseList,
    }),
  )
  await page.goto(url)
  await expect(page.locator("#recent")).toContainText("Deployed abcdef0")
  await page.goto(url + "?tab=deployments")
  await expect(page.getByRole("region", { name: "Deployments" })).toContainText("abcdef0")
})

test("a long choice keeps the review buttons on screen", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await geoip(page, (service, data) => {
    const first = data.builds.find((b) => b.name === "geoip-city")
    if (!first) throw new Error("Missing city build")
    for (let i = 0; i < 12; i++) {
      const name = "city-" + i
      data.builds.splice(1, 0, { ...first, name })
      service.buildSources?.geoip?.candidates.push(name)
    }
  })
  await page.goto(url + "?tab=settings")
  await page.getByRole("button", { name: "Choose source", exact: true }).click()
  const dialog = page.getByRole("dialog")
  const save = dialog.getByRole("button", { name: "Use this source" })
  await expect(save).toBeInViewport({ ratio: 1 })
  await dialog.getByRole("radio").first().press("ArrowUp")
  await expect(dialog.getByRole("radio").last()).toBeChecked()
  await expect(save).toBeEnabled()
  await dialog.getByRole("button", { name: "YAML" }).click()
  await expect(save).toBeInViewport({ ratio: 1 })
})

test("an init container can switch sources but cannot deploy an image", async ({ page }) => {
  await geoip(page, (service) => {
    const container = service.containers.find((c) => c.name === "geoip")
    if (!container || !service.buildSources?.geoip) throw new Error("Missing geoip source")
    service.containers.unshift({ ...container, name: "app", image: "nginx" })
    container.init = true
    service.buildSources.geoip.build = "geoip-city"
  })
  await page.goto(url + "?tab=settings")
  await page.getByRole("button", { name: "Choose another source" }).click()
  await expect(page.getByRole("dialog")).toContainText("geoip-country")
  await page.goto(url + "?tab=deployments")
  await expect(page.getByText("Branch main", { exact: false }).first()).toBeVisible()
  await expect(page.getByRole("button", { name: "Deploy latest image" })).toBeHidden()
})

test("choose a source from Build again and switch it in Settings", async ({ page }) => {
  const project = async () => (await page.request.get("/api/v1/projects/analytics")).json()
  const source = async () =>
    (await project()).services.find((s: { name: string }) => s.name === "geoip").buildSources.geoip
      .build
  const dialog = page.getByRole("dialog", { name: "Choose the source of geoip" })
  await page.goto(url + "?tab=deployments")
  await expect(page.getByText("2 sources build this image")).toBeVisible()
  await page.goto(url + "?tab=settings")
  await page.getByRole("button", { name: "Choose source", exact: true }).click()
  await expect(dialog.getByRole("button", { name: "Use this source" })).toBeDisabled()
  await page.keyboard.press("Escape")
  await page.getByRole("button", { name: "Delete service" }).click()
  const review = page.getByRole("dialog")
  await expect(review.getByRole("checkbox", { name: /geoip-country/ })).not.toBeChecked()
  await expect(review.getByText("Pushes to the same image repository").first()).toBeVisible()
  await page.keyboard.press("Escape")
  await page.goto(url)
  await (await openMore(page)).getByRole("menuitem", { name: "Build again" }).click()
  await expect(dialog).toBeVisible()
  const use = dialog.getByRole("button", { name: "Build from this source" })
  await expect(use).toBeDisabled()
  await dialog
    .getByText(/geoip-country/)
    .first()
    .click()
  await use.click()
  await expect.poll(source).toBe("geoip-country")
  const builds = await (await page.request.get("/api/v1/projects/analytics/builds")).json()
  const manual = builds.runs.items.filter((r: { name: string }) => r.name.includes("-manual-"))
  expect(manual.map((r: { build: string }) => r.build)).toEqual(["geoip-country"])
  await page.goto(url + "?tab=settings")
  await page.getByRole("button", { name: "Choose another source" }).click()
  await dialog
    .getByText(/geoip-city/)
    .first()
    .click()
  await dialog.getByRole("button", { name: "Use this source" }).click()
  await expect.poll(source).toBe("geoip-city")
  await page.goto(url)
  await (await openMore(page)).getByRole("menuitem", { name: "Build again" }).click()
  await expect(page.getByRole("dialog")).toContainText("geoip-city")
})
