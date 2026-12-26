import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

test("a namespace that is not a project opens, and says how to add it", async ({ page }) => {
  await page.goto("/projects")
  const others = page.getByRole("table", { name: "Other services in the cluster" })
  await others.getByRole("link", { name: "intranet" }).click()
  const main = page.getByRole("main")
  const sections = page.getByRole("navigation", { name: "Project sections" })
  await expect(main).toContainText("These services aren't in Zeabur OSS yet")
  await expect(sections).toContainText("Not added")
  await expect(sections.getByRole("link", { name: "Settings" })).toHaveCount(0)
  await expect(page.getByRole("link", { name: "Create service" })).toHaveCount(0)
  await sections.getByRole("link", { name: "handbook" }).click()
  await expect(main.getByRole("heading", { name: "handbook", level: 1 })).toBeVisible()
  await page.goBack()

  await page.getByRole("button", { name: "Add to Zeabur OSS" }).click()
  await expect(page.getByRole("dialog", { name: "Add intranet to Zeabur OSS" })).toContainText(
    "Nothing in it changes.",
  )
})

test("without the right to add a namespace, the button says which right is missing", async ({
  page,
}) => {
  await page.route("**/api/v1/projects/intranet/namespace", async (route) => {
    const answer = await route.fetch()
    const namespace = (await answer.json()) as Schemas.ProjectNamespace
    await route.fulfill({
      json: { ...namespace, canAdopt: { allowed: false, denied: true }, labelsGuarded: true },
    })
  })
  await page.goto("/projects/intranet")
  await page.getByRole("button", { name: "Add to Zeabur OSS" }).click()
  await expect(
    page.getByRole("dialog", { name: "You don't have permission to change intranet" }),
  ).toContainText("zeabur-manage")
})

test("a person who may not list the namespaces is still told that one is not added", async ({
  page,
}) => {
  await page.route("**/api/v1/projects", (route) =>
    route.fulfill({ status: 403, json: { title: "Forbidden", status: 403 } }),
  )
  await page.goto("/projects/intranet/settings")
  await expect(page).toHaveURL(/\/projects\/intranet$/)
  await expect(page.getByRole("main")).toContainText("These services aren't in Zeabur OSS yet")
})

test("a system namespace opens, and cannot be added", async ({ page }) => {
  await page.goto("/projects")
  await page.getByRole("switch", { name: "Show system components" }).click()
  await page
    .getByRole("table", { name: "Other services in the cluster" })
    .getByRole("link", { name: "kube-system" })
    .click()
  await expect(page.getByRole("main")).toContainText("System components")
  await expect(page.getByRole("main")).toContainText("coredns")
  await expect(page.getByRole("button", { name: "Add to Zeabur OSS" })).toHaveCount(0)

  await page.goto("/projects/kube-system/settings")
  await expect(page).toHaveURL(/\/projects\/kube-system$/)
})

test("Zeabur's own namespaces and its components are system components", async ({ page }) => {
  await page.goto("/projects")
  const others = page.getByRole("table", { name: "Other services in the cluster" })
  await expect(others.getByRole("link", { name: "intranet" })).toBeVisible()
  for (const name of ["zeabur-s3-destinations", "observability"])
    await expect(others.getByRole("link", { name })).toHaveCount(0)
  await page.getByRole("switch", { name: "Show system components" }).click()
  for (const name of ["zeabur-s3-destinations", "observability"])
    await expect(others.getByRole("link", { name })).toBeVisible()
})

test("a system namespace that was added can only be removed again", async ({ page }) => {
  const name = "zeabur-s3-destinations"
  await page.route(`**/api/v1/projects/${name}/namespace`, async (route) => {
    const namespace = (await (await route.fetch()).json()) as Schemas.ProjectNamespace
    await route.fulfill({ json: { ...namespace, adopted: true } })
  })
  await page.goto(`/projects/${name}/settings`)
  const main = page.getByRole("main")
  await expect(main.getByRole("button", { name: "Remove" })).toBeVisible()
  await expect(main.getByRole("button", { name: "Pause" })).toHaveCount(0)
  await expect(main.getByRole("button", { name: "Delete" })).toHaveCount(0)
})

test("a namespace without services says so once, with the way to add it", async ({ page }) => {
  await page.goto("/projects/default")
  const main = page.getByRole("main")
  await expect(main).toContainText("No services here")
  await expect(main).not.toContainText("These services aren't in Zeabur OSS yet")
  await expect(main.getByRole("button", { name: "Add to Zeabur OSS" })).toBeVisible()
})

test("the command palette creates nothing in a namespace that is not a project", async ({
  page,
}) => {
  await page.goto("/projects/intranet")
  await expect(page.getByRole("main")).toContainText("These services aren't in Zeabur OSS yet")
  await page.getByRole("button", { name: /Search/ }).click()
  await expect(page.getByRole("option", { name: /intranet.*Not added/ })).toBeVisible()
  await expect(page.getByRole("option", { name: /Create in intranet/ })).toHaveCount(0)
})
