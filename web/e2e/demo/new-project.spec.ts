import { expect, test } from "../fixtures"

test("a project is created from one name and opens the page for its first service", async ({
  page,
}) => {
  await page.goto("/projects")
  await page.getByRole("button", { name: "Create project" }).click()
  const dialog = page.getByRole("dialog", { name: "Create project" })
  const name = dialog.getByRole("textbox", { name: "Name", exact: true })
  const create = dialog.getByRole("button", { name: "Create project" })
  await create.click()
  await expect(dialog).toContainText("Enter a name.")

  // A name in use gets a number, before anything is sent.
  await name.fill("Shop")
  await expect(dialog).toContainText("Its name in the cluster is shop-2")

  await name.fill("Corner Bakery")
  await create.click()
  await expect(page).toHaveURL(/\/projects\/corner-bakery\/create$/)
  await page.goto("/projects")
  await expect(page.getByRole("main")).toContainText("Corner Bakery")
})

test("a name without Latin letters asks for the one in the cluster", async ({ page }) => {
  await page.goto("/projects")
  await page.getByRole("button", { name: "Create project" }).click()
  const dialog = page.getByRole("dialog", { name: "Create project" })
  await dialog.getByRole("textbox", { name: "Name", exact: true }).fill("線上商店")
  const cluster = dialog.getByRole("textbox", { name: "Name in the cluster" })
  await dialog.getByRole("button", { name: "Create project" }).click()
  await expect(dialog).toContainText("enter a name in Latin letters")
  await cluster.fill("shop")
  await expect(dialog).toContainText("This name is in use.")
})

test("a name taken by a namespace the person cannot see gets another suggestion", async ({
  page,
}) => {
  await page.route("**/api/v1/projects/vault/plan", (route) =>
    route.fulfill({
      status: 409,
      contentType: "application/problem+json",
      json: {
        type: "/problems/already-exists",
        title: "It already exists",
        status: 409,
        detail: 'namespaces "vault" already exists',
        fix: "Choose another name.",
        kind: "already-exists",
        summary: { key: "problem.summary.already-exists" },
      },
    }),
  )
  await page.goto("/projects")
  await page.getByRole("button", { name: "Create project" }).click()
  const dialog = page.getByRole("dialog", { name: "Create project" })
  await dialog.getByRole("textbox", { name: "Name", exact: true }).fill("Vault")
  await dialog.getByRole("button", { name: "Create project" }).click()
  await expect(dialog.getByRole("alert")).toContainText(
    "vault is already in use. Its name in the cluster is vault-2",
  )
  await dialog.getByRole("button", { name: "Change", exact: true }).click()
  await expect(dialog.getByRole("textbox", { name: "Name in the cluster" })).toHaveValue("vault-2")
})
