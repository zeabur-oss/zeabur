import { readFile, writeFile } from "node:fs/promises"
import type { Page } from "@playwright/test"

import type { ProjectDocument } from "../src/api/zeabur.ts"
import { expect, filesIdle, openReplicas, test } from "./fixtures.ts"

// A replica's files against e2e/manifests/files.yaml, which scripts/e2e-ui.sh applies.
const namespace = `${process.env.ZEABUR_E2E_NAMESPACE ?? "zeabur-e2e"}-files`
const project = `/projects/${encodeURIComponent(namespace)}`

const panel = (page: Page) => page.getByRole("tabpanel", { name: "Files", exact: true })
const row = (page: Page, name: string) =>
  panel(page).getByRole("grid", { name: "Files" }).getByRole("row", { name, exact: true })
const place = (page: Page, name: RegExp) => panel(page).getByRole("button", { name }).first()

async function openFiles(page: Page, service: string) {
  await page.goto(`${project}/services/Deployment/${service}`)
  const replicas = await openReplicas(page)
  await replicas
    .getByRole("link", { name: /^Files of / })
    .first()
    .click()
  await expect(panel(page)).toBeVisible()
}

async function action(page: Page, name: string, does: string) {
  await filesIdle(page)
  await row(page, name).click({ button: "right" })
  await page.getByRole("menuitem", { name: does, exact: true }).click()
}

async function type(page: Page, name: string) {
  await page.getByRole("textbox", { name: "New name" }).fill(name)
  await page.keyboard.press("Enter")
  await expect(row(page, name)).toBeVisible({ timeout: 30_000 })
}

test("a claim's files are listed, previewed, downloaded, changed and taken back", async ({
  page,
}, info) => {
  await openFiles(page, "keeper")
  await place(page, /^scratch/).click({ timeout: 30_000 })
  await expect(panel(page)).toContainText("Files here are deleted when the replica is replaced")
  await place(page, /^data/).click()
  await expect(panel(page)).toContainText("On disk keeper-data")
  await expect(row(page, "-odd name.txt")).toBeVisible()

  await row(page, "hello.txt").dblclick()
  const contents = panel(page).getByRole("textbox", { name: "Contents of hello.txt" })
  await expect(contents).toContainText("zeabur-e2e-files")
  const [download] = await Promise.all([
    page.waitForEvent("download"),
    panel(page)
      .getByRole("link", { name: /^Download/ })
      .click(),
  ])
  expect(download.suggestedFilename()).toBe("hello.txt")
  expect(await readFile(await download.path(), "utf8")).toBe("zeabur-e2e-files\n")
  await contents.fill("edited")
  await panel(page).getByRole("button", { name: "Save changes", exact: true }).click()
  await expect(page.getByText("Saved hello.txt")).toBeVisible()
  await page.reload()
  await expect(contents).toHaveText("edited")
  await panel(page).getByRole("button", { name: "Up one folder" }).click()

  await panel(page).getByRole("button", { name: "New", exact: true }).click()
  await page.getByRole("menuitem", { name: "New folder", exact: true }).click()
  await type(page, "reports")
  await action(page, "reports", "Rename")
  await type(page, "reports 2024")

  const upload = info.outputPath("--upload me.txt")
  await writeFile(upload, "uploaded\n")
  const picker = panel(page).locator('input[type="file"]')
  await picker.setInputFiles(upload)
  await expect(row(page, "--upload me.txt")).toBeVisible({ timeout: 30_000 })
  await picker.setInputFiles(upload)
  await page
    .getByRole("dialog", { name: "--upload me.txt is already here" })
    .getByRole("button", { name: "Keep both", exact: true })
    .click()
  await expect(row(page, "--upload me-2.txt")).toBeVisible({ timeout: 30_000 })

  await filesIdle(page)
  await row(page, "--upload me.txt").dragTo(row(page, "reports 2024"))
  await expect(row(page, "--upload me.txt")).toHaveCount(0)
  await filesIdle(page)
  await panel(page).getByRole("grid", { name: "Files" }).press("ControlOrMeta+z")
  await expect(row(page, "--upload me.txt")).toBeVisible({ timeout: 30_000 })
  await action(page, "--upload me.txt", "Copy")
  await row(page, "reports 2024").dblclick()
  await expect(panel(page).getByRole("button", { name: "Choose files" })).toBeVisible()
  await filesIdle(page)
  await panel(page).getByRole("grid", { name: "Files" }).press("ControlOrMeta+v")
  await expect(row(page, "--upload me.txt")).toBeVisible({ timeout: 30_000 })
  await panel(page).getByRole("button", { name: "Up one folder" }).click()

  await panel(page).getByRole("button", { name: "Search files" }).click()
  await panel(page).getByRole("textbox", { name: "Search this folder" }).fill("upload me.txt")
  await expect(row(page, "--upload me.txt")).toHaveCount(2)
  await panel(page).getByRole("button", { name: "Close search" }).click()

  await action(page, "reports 2024", "Delete")
  const remove = page.getByRole("dialog", { name: "Delete reports 2024" })
  await remove.getByRole("button", { name: "Delete", exact: true }).click()
  await expect(row(page, "reports 2024")).toHaveCount(0)
})

test("a Secret's files show their names only, and their contents stay behind the reveal", async ({
  page,
}) => {
  await openFiles(page, "keeper")
  await place(page, /^keeper\s?Secret/).click({ timeout: 30_000 })
  await row(page, "token").dblclick()
  await expect(panel(page).getByText("The contents are hidden")).toBeVisible()
  await expect(panel(page).getByText("zeabur-e2e-files-secret")).toHaveCount(0)
  await panel(page).getByRole("button", { name: "Show contents", exact: true }).last().click()
  await expect(panel(page).getByText("zeabur-e2e-files-secret")).toBeVisible()

  const document = (await (
    await page.request.get(`/api/v1/projects/${namespace}`)
  ).json()) as ProjectDocument
  const pod = document.services.find((s) => s.name === "keeper")?.pods[0]?.name
  expect(pod).toBeTruthy()
  for (const path of ["/etc/keeper/token", "/etc/keeper/..data/token"]) {
    const read = await page.request.get(
      `/api/v1/projects/${namespace}/pods/${pod}/files/content?path=${encodeURIComponent(path)}`,
    )
    expect(read.status()).toBe(409)
    expect(await read.text()).not.toContain("zeabur-e2e-files-secret")
  }
})

test("a ConfigMap key mounted as a file opens as that file", async ({ page }) => {
  await openFiles(page, "keeper")
  await place(page, /^nginx\.conf/).click({ timeout: 30_000 })
  await expect(panel(page).getByText("events {}")).toBeVisible()
  await expect(panel(page)).toContainText("From config file keeper-config")
  await expect(panel(page).getByText("Not a directory")).toHaveCount(0)
})

test("a crashing container shows what it mounts and opens the Secret behind it", async ({
  page,
}) => {
  await openFiles(page, "crashing")
  await expect(panel(page).getByText(/^The replica is not running/)).toBeVisible({
    timeout: 30_000,
  })
  await panel(page).getByRole("button", { name: "Edit keeper-secret" }).click()
  await expect(page.getByRole("dialog", { name: /keeper-secret/ })).toBeVisible()
})

test("a distroless image's claim is read through a debug container", async ({ page }) => {
  await openFiles(page, "distroless")
  const offer = panel(page)
  await expect(offer).toContainText("The files of this image can't be shown", { timeout: 30_000 })
  await offer.getByRole("button", { name: "Add a debug container", exact: true }).click()
  const dialog = page.getByRole("dialog", { name: "Add a debug container" })
  // The review names the op as the terminal does.
  await dialog.getByRole("button", { name: "Open debug terminal", exact: true }).click()
  await expect(offer).toContainText("through debug container", { timeout: 60_000 })
  await expect(offer.getByRole("button", { name: "Choose files" })).toBeVisible()
})
