import { readFile, writeFile } from "node:fs/promises"
import type { Page } from "@playwright/test"

import type { ProjectDocument } from "../src/api/zeabur.ts"
import { expect, openReplicas, test } from "./fixtures.ts"

// A replica's files against e2e/manifests/files.yaml, which scripts/e2e-ui.sh applies.
const namespace = `${process.env.ZEABUR_E2E_NAMESPACE ?? "zeabur-e2e"}-files`
const project = `/projects/${encodeURIComponent(namespace)}`

const panel = (page: Page) => page.getByRole("tabpanel", { name: "Files", exact: true })
const folder = (page: Page, path: string) =>
  panel(page).getByRole("table", { name: path, exact: true })
const mounts = (page: Page) => folder(page, "Mounted folders and files")

async function openFiles(page: Page, service: string) {
  await page.goto(`${project}/services/Deployment/${service}`)
  const replicas = await openReplicas(page)
  await replicas
    .getByRole("link", { name: /^Files of / })
    .first()
    .click()
  await expect(panel(page).getByRole("table")).toBeVisible({ timeout: 30_000 })
}

async function goTo(page: Page, path: string) {
  await panel(page).getByRole("button", { name: "Go to", exact: true }).click()
  await page.getByRole("menuitem").filter({ hasText: path }).first().click()
}

async function rowAction(page: Page, path: string, name: string, action: string) {
  await folder(page, path)
    .getByRole("button", { name: `Actions for ${name}` })
    .click()
  await page.getByRole("menuitem", { name: action }).click()
}

test("a claim's files are listed, previewed, downloaded and changed after a confirmation", async ({
  page,
}, info) => {
  await openFiles(page, "keeper")
  await goTo(page, "/scratch")
  await expect(panel(page)).toContainText("Files here are deleted when the replica is replaced.")
  await goTo(page, "/data")
  await expect(panel(page)).toContainText("From disk keeper-data.")
  const data = folder(page, "/data")
  await expect(data.getByRole("button", { name: "-odd name.txt", exact: true })).toBeVisible()

  await data.getByRole("button", { name: "hello.txt", exact: true }).click()
  await expect(panel(page).getByText("zeabur-e2e-files", { exact: true })).toBeVisible()
  const [download] = await Promise.all([
    page.waitForEvent("download"),
    panel(page).getByRole("link", { name: "Download" }).click(),
  ])
  expect(download.suggestedFilename()).toBe("hello.txt")
  expect(await readFile(await download.path(), "utf8")).toBe("zeabur-e2e-files\n")
  await panel(page).getByRole("button", { name: "Edit file", exact: true }).click()
  await panel(page).getByRole("textbox", { name: "Contents of hello.txt" }).fill("edited\n")
  await panel(page).getByRole("button", { name: "Save", exact: true }).click()
  // The editor closes once the file is saved.
  await expect(panel(page).getByRole("button", { name: "Edit file", exact: true })).toBeVisible()
  await expect(panel(page).getByText("edited", { exact: true })).toBeVisible()
  await panel(page).getByRole("button", { name: "data", exact: true }).click()

  const newFolder = async () => {
    await panel(page).getByRole("button", { name: "Folder actions", exact: true }).click()
    await page.getByRole("menuitem", { name: "New folder", exact: true }).click()
  }
  await newFolder()
  const create = page.getByRole("dialog", { name: "New folder" })
  await expect(create.getByRole("button", { name: "Create", exact: true })).toBeDisabled()
  await create.getByRole("button", { name: "Cancel", exact: true }).click()
  await expect(create).toBeHidden()
  await newFolder()
  await create.getByRole("textbox", { name: "Folder name" }).fill("reports")
  await create.getByRole("button", { name: "Create", exact: true }).click()
  await expect(data.getByRole("button", { name: "reports", exact: true })).toBeVisible()

  await rowAction(page, "/data", "reports", "Rename")
  const rename = page.getByRole("dialog", { name: "Rename reports" })
  await rename.getByRole("textbox", { name: "New name" }).fill("reports 2024")
  await rename.getByRole("button", { name: "Rename", exact: true }).click()
  await expect(data.getByRole("button", { name: "reports 2024", exact: true })).toBeVisible()

  const upload = info.outputPath("--upload me.txt")
  await writeFile(upload, "uploaded\n")
  for (const replaced of [false, true]) {
    await panel(page).locator('input[type="file"]').setInputFiles(upload)
    const confirm = page.getByRole("dialog", { name: "Upload 1 file" })
    await expect(confirm).toContainText("--upload me.txt")
    await expect(confirm.getByText("Replaces", { exact: true })).toHaveCount(replaced ? 1 : 0)
    await confirm.getByRole("button", { name: "Upload", exact: true }).click()
    await expect(panel(page).getByText("Upload finished")).toBeVisible({ timeout: 30_000 })
    await expect(data.getByRole("button", { name: "--upload me.txt", exact: true })).toBeVisible()
  }

  await rowAction(page, "/data", "--upload me.txt", "Delete")
  const remove = page.getByRole("dialog", { name: "Delete --upload me.txt" })
  await expect(remove).toContainText("keeper-data")
  await remove.getByRole("button", { name: "Delete --upload me.txt", exact: true }).click()
  await expect(data.getByRole("button", { name: "--upload me.txt", exact: true })).toHaveCount(0)
})

test("a Secret's files show their names only, and their contents stay behind the reveal", async ({
  page,
}) => {
  await openFiles(page, "keeper")
  await goTo(page, "/etc/keeper")
  await folder(page, "/etc/keeper").getByRole("button", { name: "token", exact: true }).click()
  await expect(panel(page).getByText("The contents are hidden.")).toBeVisible()
  await expect(panel(page).getByText("zeabur-e2e-files-secret")).toHaveCount(0)
  await panel(page).getByRole("button", { name: "Show contents", exact: true }).click()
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
  await goTo(page, "/etc/nginx/nginx.conf")
  await expect(panel(page).getByText("events {}")).toBeVisible()
  await expect(panel(page)).toContainText("From config file keeper-config.")
  await expect(panel(page).getByText("Not a directory")).toHaveCount(0)
})

test("a crashing container shows what it mounts and opens the Secret behind it", async ({
  page,
}) => {
  await openFiles(page, "crashing")
  await expect(panel(page).getByText("The replica is not running")).toBeVisible()
  const token = mounts(page).getByRole("button", { name: /\/etc\/app\/token/ })
  await expect(token).toContainText("keeper-secret")
  await token.click()
  await expect(page.getByRole("dialog", { name: /keeper-secret/ })).toBeVisible()
})

test("a distroless image's claim is read through a debug container", async ({ page }) => {
  await openFiles(page, "distroless")
  const offer = panel(page)
  await expect(offer).toContainText("This image has no tar")
  await expect(mounts(page).getByRole("row", { name: /\/data/ })).toBeVisible()
  await offer.getByRole("button", { name: "Add a debug container", exact: true }).click()
  const dialog = page.getByRole("dialog", { name: "Add a debug container" })
  // The review names the op as the terminal does.
  await dialog.getByRole("button", { name: "Open debug terminal", exact: true }).click()
  await expect(offer).toContainText("through debug container", { timeout: 60_000 })
  await mounts(page)
    .getByRole("button", { name: /\/data/ })
    .click()
  await expect(offer.getByText("Empty folder.")).toBeVisible()
})
