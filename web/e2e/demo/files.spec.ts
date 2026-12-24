import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures"

const web = "/projects/shop/services/Deployment/web"
const panel = (page: Page) => page.getByRole("tabpanel", { name: "Files", exact: true })
const list = (page: Page, path: string) =>
  panel(page).getByRole("table", { name: path, exact: true })

test("the files open where the program starts, and a link opens the same folder", async ({
  page,
}) => {
  await page.goto(`${web}?tab=files`)
  const app = list(page, "/app")
  await expect(app.getByRole("row", { name: /^config/ })).toContainText("Config fileweb-files")
  await expect(app.getByRole("row", { name: /^certs/ })).toContainText("Secretweb-certs")
  await app.getByRole("button", { name: "public", exact: true }).click()
  await expect(list(page, "/app/public")).toBeVisible()
  await page.reload()
  await expect(list(page, "/app/public")).toBeVisible()

  await panel(page)
    .getByRole("button", { name: /^Replica / })
    .click()
  await page.getByRole("menuitem", { name: /fghij/ }).click()
  await expect(page).toHaveURL(/pod=web-7c9d8-fghij/)
  await expect(list(page, "/app/public")).toBeVisible()
  await page.goBack()
  await page.goBack()
  await expect(app).toBeVisible()
})

test("a database opens at its disk", async ({ page }) => {
  await page.goto("/projects/shop/services/StatefulSet/db?tab=files")
  await expect(list(page, "/data")).toBeVisible()
  await expect(panel(page)).toContainText("From disk data-db-0.")
})

test("a file is edited where it is shown, and typed text is not lost by leaving", async ({
  page,
}) => {
  await page.goto(`${web}?tab=files&path=/app&file=server.js`)
  await panel(page).getByRole("button", { name: "Edit file" }).click()
  const contents = panel(page).getByRole("textbox", { name: "Contents of server.js" })
  // The demo keeps what an earlier run wrote.
  const text = `console.log(${Date.now()})`
  await contents.fill(`${text}\n`)
  await page.getByRole("tab", { name: "Overview" }).click()
  const leave = page.getByRole("dialog", { name: "Leave without saving?" })
  await leave.getByRole("button", { name: "Stay" }).click()
  await expect(contents).toHaveValue(`${text}\n`)
  await panel(page).getByRole("button", { name: "Save", exact: true }).click()
  await expect(contents).toBeHidden()
  await expect(panel(page).getByText(text)).toBeVisible()
})

test("saving does not replace a file that someone else changed, however often it is tried", async ({
  page,
}) => {
  const address = `${web}?tab=files&path=/app&file=server.js`
  const edit = async (tab: Page, text: string) => {
    await tab.goto(address)
    await panel(tab).getByRole("button", { name: "Edit file" }).click()
    await panel(tab).getByRole("textbox").fill(text)
  }
  const save = (tab: Page) => panel(tab).getByRole("button", { name: "Save", exact: true })
  await edit(page, `mine(${Date.now()})`)
  const other = await page.context().newPage()
  const theirs = `theirs(${Date.now()})`
  await edit(other, theirs)
  await save(other).click()
  await expect(panel(other).getByText(theirs)).toBeVisible()

  for (let attempt = 0; attempt < 2; attempt++) {
    const read = page.waitForResponse((answer) => answer.url().includes("/preview"))
    await save(page).click()
    await read
    await expect(panel(page).getByRole("alert")).toContainText("The file changed")
    await expect(save(page)).toBeEnabled()
  }
  await panel(page).getByRole("button", { name: "Cancel" }).click()
  await expect(panel(page).getByText(theirs)).toBeVisible()
})

test("a config file's file is saved as a reviewed change of the config file", async ({ page }) => {
  await page.goto(`${web}?tab=files&path=/app/config&file=app.yaml`)
  await panel(page).getByRole("button", { name: "Edit file" }).click()
  await panel(page).getByRole("textbox").fill("theme: dark\n")
  await panel(page).getByRole("button", { name: "Review changes" }).click()
  await expect(page.getByRole("dialog", { name: /web-files/ })).toContainText("app.yaml")
})

test("a secret's file shows only on request", async ({ page }) => {
  await page.goto(`${web}?tab=files&path=/app/certs&file=client.key`)
  await expect(panel(page).getByText("The contents are hidden.")).toBeVisible()
  await expect(panel(page).getByRole("link", { name: "Download" })).toHaveCount(0)
  await panel(page).getByRole("button", { name: "Show contents" }).click()
  await expect(panel(page).getByText("BEGIN DEMO")).toBeVisible()
})

test("files dropped on the list are uploaded after a question", async ({ page }) => {
  await page.goto(`${web}?tab=files&path=/app/public`)
  await expect(list(page, "/app/public")).toBeVisible()
  const transfer = await page.evaluateHandle(() => {
    const data = new DataTransfer()
    data.items.add(new File(["User-agent: *"], "robots.txt"))
    return data
  })
  const zone = panel(page).getByRole("group", { name: /drop here/ })
  await zone.dispatchEvent("dragenter", { dataTransfer: transfer })
  await expect(zone).toContainText("Release to upload to /app/public")
  await zone.dispatchEvent("drop", { dataTransfer: transfer })
  const upload = page.getByRole("dialog", { name: "Upload 1 file" })
  await upload.getByRole("button", { name: "Upload", exact: true }).click()
  await expect(
    list(page, "/app/public").getByRole("button", { name: "robots.txt", exact: true }),
  ).toBeVisible()
})

test("a replica that is not running offers its config files and a running replica", async ({
  page,
}) => {
  await page.goto(
    "/projects/shop/services/Deployment/worker?tab=files&pod=worker-84c2d-w2e5r&path=/app",
  )
  await expect(panel(page).getByText("Replica w2e5r is not running")).toBeVisible()
  await panel(page)
    .getByRole("button", { name: /\/app\/config/ })
    .click()
  const editor = page.getByRole("dialog", { name: /worker-files/ })
  await expect(editor).toContainText("app.yaml")
  await editor.getByRole("button", { name: "Close", exact: true }).click()
  await panel(page).getByRole("button", { name: "View replica h7j6k" }).click()
  await expect(list(page, "/app")).toBeVisible()
})

test("an image without tar says so, and an empty folder says something else", async ({ page }) => {
  await page.goto("/projects/shop/services/Deployment/error-pages?tab=files")
  await expect(panel(page).getByText("This image has no tar")).toBeVisible()
  await expect(panel(page).getByRole("button", { name: "Add a debug container" })).toBeEnabled()
  await page.goto(`${web}?tab=files&path=/tmp`)
  await expect(panel(page).getByText("Empty folder.")).toBeVisible()
})
