import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

const api = "/projects/shop/services/Deployment/api"

test("Overview names what a service works with, and the trouble of what it needs", async ({
  page,
}) => {
  await page.route("**/api/v1/projects/shop", async (route) => {
    const response = await route.fetch()
    const body = (await response.json()) as Schemas.Project
    const services = body.services.map((s) =>
      s.name === "db" || s.name === "web"
        ? { ...s, status: { ...s.status, health: "fail" as const, word: "failed" as const } }
        : s,
    )
    await route.fulfill({ response, json: { ...body, services } })
  })
  await page.goto(api)
  const fact = (name: string) =>
    page.getByRole("main").locator("dl > div").filter({ hasText: name })
  await expect(fact("Connects to")).toContainText(/db.*Failed.*redis/)
  await expect(fact("Used by")).toContainText("web")
  await expect(fact("Used by")).not.toContainText("Failed")
  await fact("Connects to").getByRole("link", { name: "db" }).click()
  await expect(page).toHaveURL(/StatefulSet\/db/)
})

test("Networking gives the evidence of each relation and where it was read", async ({ page }) => {
  await page.goto(`${api}?tab=networking`)
  const related = page.getByRole("region", { name: "Related services" })
  await expect(related).toContainText("DATABASE_HOST")
  await expect(related).toContainText("Guessed from variables")
  await related.getByRole("link", { name: "See the variables of web" }).click()
  await expect(page).toHaveURL(/Deployment\/web\?tab=variables/)
})
