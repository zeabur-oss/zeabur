import type { Page } from "@playwright/test"

import { expect, openMore, readOnly, test } from "../fixtures"

const web = "/projects/shop/services/Deployment/web"
const numbers = (page: Page) => page.getByRole("region", { name: "Key numbers" })
const places = (page: Page) => numbers(page).getByRole("list").first().getByRole("listitem")
const place = (page: Page, name: string) => places(page).filter({ hasText: new RegExp(`^${name}`) })
const security = (page: Page) => page.getByRole("region", { name: "Security" })

const failed = (code: number) => ({ code, reason: "Failed", message: "failed" })

/** Answers a read with what the demo says, with `field` failed. */
const fail = (page: Page, read: string, field: string, code: number) =>
  page.route(new RegExp(`^[^?]*/api/v1/projects/.*/${read}(\\?|$)`), async (route) => {
    const response = await route.fetch()
    const json = { ...(await response.json()), [field]: { error: failed(code) } }
    await route.fulfill({ response, json })
  })

for (const { kind, path, shown } of [
  { kind: "a public service", path: web, shown: ["Requests", "Error rate", "Response time"] },
  {
    kind: "a service that a queue scales",
    path: "/projects/payments/services/Deployment/webhooks",
    shown: ["Waiting work", "Ready replicas", "Memory"],
  },
  {
    kind: "a scheduled job",
    path: "/projects/shop/services/CronJob/nightly-report",
    shown: ["Last run", "Duration", "Next run"],
  },
  {
    kind: "a database",
    path: "/projects/lab/databases/postgresql/pg",
    shown: ["Storage", "Memory", "CPU"],
  },
  {
    kind: "an object store",
    path: "/projects/lab/object-storage/files",
    shown: ["Storage", "Memory", "CPU"],
  },
  {
    kind: "a service with a disk",
    path: "/projects/analytics/services/StatefulSet/clickhouse",
    shown: ["Storage", "Memory", "CPU"],
  },
  {
    kind: "a service without a domain",
    path: "/projects/lab/services/Deployment/storefront",
    shown: ["Restarts", "Memory", "CPU"],
  },
])
  test(`${kind} shows ${shown.join(", ")}`, async ({ page }) => {
    await page.goto(path)
    await expect(places(page)).toContainText(shown)
  })

test("a pressed number shows over time, and stays in its place", async ({ page }) => {
  await page.goto(web)
  const errors = numbers(page).getByRole("button", { name: "Error rate" })
  await expect(numbers(page).getByRole("button", { name: "Requests" })).toHaveAttribute(
    "aria-pressed",
    "true",
  )
  await expect(errors).toBeVisible()
  const place = async () => {
    const box = await errors.boundingBox()
    return { x: box?.x, y: box?.y }
  }
  const before = await place()
  await errors.click()
  await expect(errors).toHaveAttribute("aria-pressed", "true")
  await expect(numbers(page).locator(".recharts-surface")).toBeVisible()
  expect(await place()).toEqual(before)
})

test("while every request fails there is no response time", async ({ page }) => {
  await page.goto("/projects/blog/services/Deployment/web")
  await expect(place(page, "Error rate")).toContainText("100%")
  await expect(place(page, "Response time")).toContainText("No successful requests")
  await expect(place(page, "Response time")).not.toContainText("ms")
})

test("a scheduled job shows how its last runs ended", async ({ page }) => {
  await page.goto("/projects/shop/services/CronJob/nightly-report")
  await expect(numbers(page).getByRole("img", { name: /, failed/ })).toBeVisible()
  await page.getByRole("button", { name: "See runs" }).click()
  await expect(page).toHaveURL(/tab=deployments/)
  await expect(page.getByRole("region", { name: "Runs" }).getByText("Failed")).toBeVisible()
})

test("a queue at 0 replicas is not called empty", async ({ page }) => {
  await page.goto("/projects/analytics/services/Deployment/uploader")
  await expect(place(page, "Waiting work")).toContainText("Not measured at 0 replicas")
  await expect(place(page, "Waiting work")).toContainText("–")
})

test.describe("numbers that could not be read", () => {
  test("requests say so and why, and are not 0", async ({ page }) => {
    await fail(page, "requests", "points", 502)
    await page.goto(web)
    await expect(place(page, "Requests")).toContainText("Couldn't read")
    await expect(place(page, "Requests")).toContainText("The metrics store didn't respond")
    await expect(place(page, "Error rate")).toContainText("Couldn't read")
  })

  test("memory and CPU say so and why", async ({ page }) => {
    await fail(page, "usage", "pods", 503)
    await page.goto("/projects/lab/services/Deployment/storefront")
    await expect(place(page, "Memory")).toContainText("Couldn't read")
    await expect(place(page, "Memory")).toContainText("metrics-server didn't respond")
  })

  test("what the person may not read is not mentioned", async ({ page }) => {
    await fail(page, "usage", "pods", 403)
    await page.goto("/projects/lab/services/Deployment/storefront")
    await expect(place(page, "Restarts")).toBeVisible()
    await expect(place(page, "Memory")).toHaveCount(0)
    await expect(numbers(page)).not.toContainText("Couldn't read")
  })
})

/** Whether the page asked the server to send a request to the site. */
function siteAsked(page: Page) {
  const seen = { asked: false }
  page.on("request", (request) => {
    if (/\/response(\?|$)/.test(request.url())) seen.asked = true
  })
  return seen
}

test("the site is not asked while request data exists", async ({ page }) => {
  const site = siteAsked(page)
  await page.goto(web)
  await expect(place(page, "Requests")).toContainText("Last 24 hours")
  await expect(security(page)).toContainText("attacked")
  expect(site.asked).toBe(false)
})

test("without request data the regular check gives the response time", async ({ page }) => {
  await fail(page, "requests", "points", 404)
  const site = siteAsked(page)
  await page.goto(web)
  await expect(place(page, "Response time")).toContainText(/\d+ ms/)
  await expect(numbers(page).locator(".recharts-surface")).toBeVisible()
  const down = numbers(page).locator(".recharts-reference-area").first()
  await down.hover({ force: true })
  await expect(numbers(page)).toContainText(/, down for \d+ minutes?, /)
  await expect(place(page, "Response time")).toContainText(/\d+ failures? in the last 24 hours/)
  expect(site.asked).toBe(false)
})

test.describe("without a metrics store, the site answers", () => {
  test.use({ demoEnv: { ZEABUR_DEMO_FORBID: "services/proxy" } })

  test("200", async ({ page }) => {
    await page.goto(web)
    await expect(place(page, "Response time")).toContainText(/\d+ ms/)
    await expect(place(page, "Response time")).toContainText(
      /Measured just now.*\S+\.\S+ answered 200/,
    )
  })

  test("then no longer, and the number says so in its place", async ({ page }) => {
    let down = false
    await page.route(/\/response(\?|$)/, async (route) => {
      const response = await route.fetch()
      const { id, url } = await response.json()
      await route.fulfill({
        response,
        json: down ? { id, url, failed: "timeout" } : { id, url, status: 200, seconds: 0.02 },
      })
    })
    await page.goto(web)
    await expect(place(page, "Response time")).toContainText("answered 200")
    down = true
    await (await openMore(page)).getByRole("menuitem", { name: /^Refresh/ }).click()
    await expect(place(page, "Response time")).toContainText("Couldn't reach it from the cluster")
  })

  test("no address, which points at the DNS", async ({ page }) => {
    await page.route(/\/response(\?|$)/, async (route) => {
      const response = await route.fetch()
      const { id, url } = await response.json()
      await route.fulfill({ response, json: { id, url, failed: "unresolved" } })
    })
    await page.goto(web)
    await expect(
      numbers(page).getByRole("button", {
        name: /^The cluster couldn't find an IP address for \S+/,
      }),
    ).toBeVisible()
  })

  test("404, which is no fault", async ({ page }) => {
    await page.goto("/projects/blog/services/Deployment/web")
    await expect(place(page, "Response time")).toContainText(/\S+\.\S+ answered 404/)
    await expect(place(page, "Response time")).toContainText(/\d+ ms/)
  })

  test("502, which visitors see", async ({ page }) => {
    await page.goto("/projects/analytics/services/Deployment/dashboard")
    await expect(place(page, "Website")).toContainText("HTTP 502")
    await expect(place(page, "Website")).toContainText(/\S+\.\S+ shows an error page/)
  })

  test("nothing in time, which says only that the cluster couldn't reach it", async ({ page }) => {
    await page.goto("/projects/payments/services/Deployment/api")
    await expect(places(page).first()).toContainText("Ready replicas", { timeout: 25_000 })
    await expect(
      numbers(page).getByRole("button", { name: /^Couldn't reach .* from the cluster/ }),
    ).toBeVisible()
  })
})

test("security has a row for each kind of finding", async ({ page }) => {
  await page.goto(web)
  await expect(security(page).getByRole("listitem")).toContainText([
    "1 secret in the image",
    "1 critical vulnerability",
    "Blocked 3 addresses that attacked shop.example.com",
  ])
  await security(page).getByRole("button", { name: "View" }).first().click()
  await expect(page).toHaveURL(/mode=findings/)
})

test("who comes back to the page sees the last attacks at once", async ({ page }) => {
  await page.goto(web)
  await expect(security(page)).toContainText("attacked")
  await page.getByRole("tab", { name: "Usage" }).click()
  await expect(security(page)).toHaveCount(0)
  // Nothing more is answered.
  await page.route("**/api/v1/**", () => {})
  await page.getByRole("tab", { name: "Overview" }).click()
  await expect(security(page)).toContainText("attacked")
  await expect(security(page)).toContainText("1 secret in the image")
})

test("attacks that may not be read have no row", async ({ page }) => {
  await page.route("**/api/v1/projects/shop/attacks", (route) =>
    route.fulfill({
      status: 403,
      contentType: "application/problem+json",
      json: { title: "Forbidden", status: 403 },
    }),
  )
  const answered = page.waitForResponse("**/api/v1/projects/shop/attacks")
  await page.goto(web)
  await answered
  await expect(security(page)).toContainText("1 secret in the image")
  await expect(security(page)).not.toContainText("attacked")
  await expect(security(page)).not.toContainText("Couldn't")
})

test("a person who may only view reads the numbers, and nothing says what is refused", async ({
  page,
}) => {
  await readOnly(page)
  for (const read of ["alerts", "attacks", "services/deployment/web/vulnerabilities"])
    await page.route(new RegExp(`/api/v1/projects/shop/${read}$`, "i"), (route) =>
      route.fulfill({
        status: 403,
        contentType: "application/problem+json",
        json: { title: "Forbidden", status: 403 },
      }),
    )
  await page.goto(web)
  await expect(places(page)).toContainText(["Requests", "Error rate", "Response time"])
  await expect(page.getByRole("region", { name: "Recent history" })).toContainText("Image updated")
  await expect(security(page)).toHaveCount(0)
  await expect(page.getByRole("tabpanel", { name: "Overview" })).not.toContainText(
    /permission|Couldn't/,
  )
})
