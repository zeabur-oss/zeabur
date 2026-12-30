import type { Page } from "@playwright/test"

import { expect, filesIdle, test } from "../fixtures"

const web = "/projects/shop/services/Deployment/web"
const store = "/projects/lab/object-storage/files"

const panel = (page: Page) => page.getByRole("tabpanel", { name: "Files", exact: true })
const list = (page: Page) => panel(page).getByRole("grid", { name: "Files" })
const row = (page: Page, name: string) => list(page).getByRole("row", { name, exact: true })
const path = (page: Page) => panel(page).getByRole("navigation", { name: "Path" })
const item = (page: Page, name: string) => page.getByRole("menuitem", { name, exact: true })
const dialog = (page: Page, name: string | RegExp) => page.getByRole("dialog", { name })
const said = (page: Page, text: string) => page.getByText(text, { exact: true })

/** Opens a folder of the demo's own; the demo keeps what an earlier run wrote. */
async function scratch(page: Page, address: string, ...files: string[]) {
  const name = `run-${Date.now()}`
  await page.goto(address)
  await panel(page).getByRole("button", { name: "New", exact: true }).click()
  await item(page, "New folder").click()
  const field = page.getByRole("textbox", { name: "New name" })
  await field.clear()
  // One key at a time: the field must not select the name again after each.
  await field.pressSequentially(name)
  await expect(field).toHaveValue(name)
  await page.keyboard.press("Enter")
  await row(page, name).dblclick()
  await expect(path(page)).toContainText(name)
  await drop(page, files)
  for (const file of files) await expect(row(page, file)).toBeVisible()
  return name
}

/** Drops files from the desktop on the list. */
async function drop(page: Page, names: string[], text = "text") {
  if (names.length === 0) return
  await filesIdle(page)
  const dataTransfer = await page.evaluateHandle(
    ([names, text]) => {
      const data = new DataTransfer()
      for (const name of names) data.items.add(new File([text], name))
      return data
    },
    [names, text] as const,
  )
  await list(page).dispatchEvent("dragover", { dataTransfer })
  await list(page).dispatchEvent("drop", { dataTransfer })
}

/** The address of the next file written to a container. */
async function written(page: Page) {
  const socket = await page.waitForEvent("websocket", (s) => s.url().includes("/files/upload?"))
  const file = new URL(socket.url().replace(/^ws/, "http").replace("/upload?", "/content?"))
  for (const name of ["size", "replace"]) file.searchParams.delete(name)
  return file.href
}

/** Lets a test hold the files written to a container until it calls what `hold` gives. Call this
 * before the page opens. */
async function holding(page: Page) {
  let held = Promise.resolve()
  await page.routeWebSocket(/\/files\/upload\?/, async (socket) => {
    await held
    socket.connectToServer()
  })
  return () => {
    let write = () => {}
    held = new Promise<void>((resolve) => (write = resolve))
    return write
  }
}

test("the files open where the program starts, and a link opens the same folder", async ({
  page,
}) => {
  await page.goto(`${web}?tab=files`)
  await expect(row(page, "config")).toContainText("Config file")
  await expect(row(page, "certs")).toContainText("Secret")
  await row(page, "public").dblclick()
  await expect(row(page, "index.html")).toBeVisible()
  await page.reload()
  await expect(row(page, "index.html")).toBeVisible()

  await panel(page)
    .getByRole("button", { name: /^Replica / })
    .click()
  await page.getByRole("menuitem", { name: /fghij/ }).click()
  await expect(page).toHaveURL(/pod=web-7c9d8-fghij/)
  await expect(row(page, "index.html")).toBeVisible()
  await page.goBack()
  await page.goBack()
  await expect(row(page, "package.json")).toBeVisible()
})

test("a folder is reached by the places, the tree, a typed path, up and back", async ({ page }) => {
  await page.goto(`${web}?tab=files`)
  await panel(page)
    .getByRole("button", { name: /^config/ })
    .first()
    .click()
  await expect(row(page, "app.yaml")).toBeVisible()
  await panel(page).getByRole("button", { name: "Up one folder" }).click()
  await expect(row(page, "server.js")).toBeVisible()
  await panel(page).getByRole("button", { name: "Back", exact: true }).click()
  await expect(row(page, "app.yaml")).toBeVisible()
  await panel(page).getByRole("button", { name: "Forward", exact: true }).click()
  await expect(row(page, "server.js")).toBeVisible()

  await panel(page).getByRole("button", { name: "Go to a path" }).click()
  await page.getByRole("textbox", { name: "Go to a path" }).fill("/app/src")
  await page.keyboard.press("Enter")
  await expect(row(page, "handler.js")).toBeVisible()
  await panel(page).getByRole("button", { name: "Go to a path" }).click()
  await page.getByRole("textbox", { name: "Go to a path" }).fill("/nowhere")
  await page.keyboard.press("Enter")
  await expect(said(page, "There is nothing at /nowhere")).toBeVisible()
})

test("the keyboard finds, opens, renames, copies and takes back", async ({ page }) => {
  await scratch(page, `${web}?tab=files&path=/tmp`, "alpha.txt", "beta.txt")
  await list(page).focus()
  await page.keyboard.press("b")
  await expect(row(page, "beta.txt")).toHaveAttribute("aria-selected", "true")

  await page.keyboard.press("F2")
  const name = page.getByRole("textbox", { name: "New name" })
  await name.fill("alpha.txt")
  await page.keyboard.press("Enter")
  await expect(panel(page).getByText("This name is already in use")).toBeVisible()
  await name.fill("gamma.txt")
  await page.keyboard.press("Enter")
  await expect(row(page, "gamma.txt")).toHaveAttribute("aria-selected", "true")

  await filesIdle(page)
  await page.keyboard.press("ControlOrMeta+z")
  await expect(row(page, "beta.txt")).toBeVisible()

  await filesIdle(page)
  await row(page, "beta.txt").click()
  await page.keyboard.press("ControlOrMeta+c")
  await page.keyboard.press("ControlOrMeta+v")
  await expect(row(page, "beta-2.txt")).toBeVisible()

  await page.keyboard.press("ControlOrMeta+a")
  await expect(panel(page).getByText(/^3 selected/)).toBeVisible()
  await page.keyboard.press("Escape")
  await page.keyboard.press("Home")
  await page.keyboard.press("Enter")
  await expect(path(page)).toContainText("alpha.txt")
})

test("Space looks into a file, and the arrows go to the one beside it", async ({ page }) => {
  await page.goto(`${web}?tab=files&path=/app/public`)
  await row(page, "index.html").click()
  await page.keyboard.press("Space")
  await expect(dialog(page, "index.html")).toContainText("<title>Shop</title>")
  await page.keyboard.press("ArrowDown")
  await expect(dialog(page, "logo.png").getByRole("img", { name: "logo.png" })).toBeVisible()
  await page.keyboard.press("Space")
  await expect(dialog(page, "logo.png")).toBeHidden()
  await expect(row(page, "logo.png")).toHaveAttribute("aria-selected", "true")
})

test("Escape gives up a new entry, and Enter takes the name it came with", async ({ page }) => {
  await scratch(page, `${web}?tab=files&path=/tmp`)
  const field = page.getByRole("textbox", { name: "New name" })
  const start = async () => {
    await panel(page).getByRole("button", { name: "New", exact: true }).click()
    await item(page, "New folder").click()
  }
  await start()
  await field.press("Escape")
  await expect(field).toHaveCount(0)
  await page.reload()
  await expect(panel(page).getByRole("button", { name: "Choose files" })).toBeVisible()

  await start()
  await field.press("Enter")
  await expect(row(page, "new-folder")).toBeVisible()
})

test("a name that is taken is asked about before anything is written", async ({ page }) => {
  await scratch(page, `${web}?tab=files&path=/tmp`, "report.txt", "notes.txt")
  await drop(page, ["report.txt"], "second")
  const asked = dialog(page, "report.txt is already here")
  await asked.getByRole("button", { name: "Skip" }).click()
  await expect(asked).toBeHidden()
  await expect(row(page, "report-2.txt")).toHaveCount(0)

  await drop(page, ["report.txt"], "second")
  await asked.getByRole("button", { name: "Keep both" }).click()
  await expect(row(page, "report-2.txt")).toBeVisible()

  await drop(page, ["report.txt"], "third")
  await asked.getByRole("button", { name: "Replace" }).click()
  await expect(asked).toBeHidden()
  await row(page, "report.txt").click()
  await page.keyboard.press("Space")
  await expect(dialog(page, "report.txt")).toContainText("third")
})

test("a folder that is there is never replaced, so nothing in it goes unseen", async ({ page }) => {
  await scratch(page, `${web}?tab=files&path=/tmp`)
  await panel(page).getByRole("button", { name: "New", exact: true }).click()
  await item(page, "New folder").click()
  await page.getByRole("textbox", { name: "New name" }).press("Enter")
  await filesIdle(page)
  await drop(page, ["new-folder"], "a file")
  const asked = dialog(page, "new-folder is already here")
  await expect(asked).toContainText("To replace a folder, delete it first.")
  await expect(asked.getByRole("button", { name: "Replace" })).toHaveCount(0)
  await asked.getByRole("button", { name: "Keep both" }).click()
  await expect(row(page, "new-folder-2")).toBeVisible()
})

test("a new folder is renamed from its menu", async ({ page }) => {
  await scratch(page, `${web}?tab=files&path=/tmp`)
  await panel(page).getByRole("button", { name: "New", exact: true }).click()
  await item(page, "New folder").click()
  const field = page.getByRole("textbox", { name: "New name" })
  await field.fill("reports")
  await page.keyboard.press("Enter")
  await filesIdle(page)
  await row(page, "reports").click({ button: "right" })
  await item(page, "Rename").click()
  await field.fill("reports 2024")
  await page.keyboard.press("Enter")
  await expect(row(page, "reports 2024")).toBeVisible()
  await expect(row(page, "reports")).toHaveCount(0)
})

test("an entry is dragged into a folder, and the menu cuts and pastes it back", async ({
  page,
}) => {
  await scratch(page, `${web}?tab=files&path=/tmp`, "moved.txt")
  await panel(page).getByRole("button", { name: "New", exact: true }).click()
  await item(page, "New folder").click()
  await page.getByRole("textbox", { name: "New name" }).press("Enter")
  await filesIdle(page)
  await row(page, "moved.txt").dragTo(row(page, "new-folder"))
  await expect(row(page, "moved.txt")).toHaveCount(0)

  await row(page, "new-folder").dblclick()
  await row(page, "moved.txt").click({ button: "right" })
  await item(page, "Cut").click()
  await panel(page).getByRole("button", { name: "Up one folder" }).click()
  await expect(row(page, "new-folder")).toBeVisible()
  await list(page).click({ button: "right", position: { x: 300, y: 300 } })
  await item(page, "Paste").click()
  await expect(row(page, "moved.txt")).toBeVisible()
})

test("a move can be taken back, and a copy keeps what is put in it", async ({ page }) => {
  await scratch(page, `${web}?tab=files&path=/tmp`, "moved.txt")
  await panel(page).getByRole("button", { name: "New", exact: true }).click()
  await item(page, "New folder").click()
  await page.getByRole("textbox", { name: "New name" }).press("Enter")
  await filesIdle(page)
  await row(page, "moved.txt").dragTo(row(page, "new-folder"))
  await expect(row(page, "moved.txt")).toHaveCount(0)
  const undo = page.getByRole("button", { name: "Undo", exact: true })
  await undo.click()
  await expect(row(page, "moved.txt")).toBeVisible()

  await filesIdle(page)
  await row(page, "new-folder").click()
  await page.keyboard.press("ControlOrMeta+c")
  await page.keyboard.press("ControlOrMeta+v")
  await row(page, "new-folder-2").dblclick()
  await drop(page, ["later.txt"])
  await expect(row(page, "later.txt")).toBeVisible()
  await expect(undo).toHaveCount(0)
  await filesIdle(page)
  await row(page, "later.txt").click()
  await page.keyboard.press("ControlOrMeta+z")
  await panel(page).getByRole("button", { name: "Up one folder" }).click()
  await expect(row(page, "new-folder-2")).toBeVisible()
})

test("the search reads the folders below", async ({ page }) => {
  await page.goto(`${web}?tab=files`)
  await panel(page).getByRole("button", { name: "Search files" }).click()
  await page.getByRole("textbox", { name: "Search this folder" }).fill("handler")
  await expect(row(page, "handler.js")).toContainText("/app/src")
  await page.getByRole("textbox", { name: "Search this folder" }).fill("nothing-like-this")
  await expect(panel(page).getByText("Nothing matches “nothing-like-this”")).toBeVisible()
})

test("what comes from the cluster stays where it is", async ({ page }) => {
  await page.goto(`${web}?tab=files`)
  await row(page, "certs").click({ button: "right" })
  await expect(item(page, "Copy path")).toBeVisible()
  await expect(item(page, "Rename")).toHaveCount(0)
  await expect(item(page, "Delete")).toHaveCount(0)
  await item(page, "Open").click()
  await row(page, "client.key").click({ button: "right" })
  await expect(item(page, "Open")).toBeVisible()
  await expect(item(page, "Download")).toHaveCount(0)
  await expect(item(page, "Copy")).toHaveCount(0)
})

async function saveOnce(page: Page) {
  await panel(page).getByRole("button", { name: "More ways to save" }).click()
  await page.getByRole("menuitem", { name: /Change only this replica/ }).click()
}

test("a kept image file can be restored at phone width", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 780 })
  await page.goto(`${web}?tab=files&path=/app&file=package.json`)
  const editor = panel(page).getByRole("textbox", { name: /Contents of package.json/ })
  await editor.fill("kept")
  const more = panel(page).getByRole("button", { name: "More ways to save" })
  await more.press("Enter")
  await expect(page.getByRole("menuitem", { name: /Save as a secret/ })).toBeVisible()
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390)
  await page.keyboard.press("Escape")
  await panel(page).getByRole("button", { name: "Save and keep" }).press("Enter")
  const review = dialog(page, "Keep /app/package.json")
  await expect(review).toContainText("can't change it")
  await expect(review).toContainText("You can restore the original file in Files")
  await expect(review).toContainText("stay online while replicas are replaced")
  await expect(review).toContainText("password or key")
  await review.getByRole("button", { name: "Save and keep" }).click()
  await expect(page.getByText("Applied", { exact: true })).toBeVisible()
  await expect(async () => {
    await page.goto(`${web}?tab=files&path=/app`)
    await expect(row(page, "package.json")).toContainText("Config file", { timeout: 3000 })
  }).toPass({ timeout: 15000 })
  await row(page, "package.json").dblclick()
  await expect(editor).toHaveText("kept")
  await editor.fill("kept again")
  await panel(page).getByRole("button", { name: "Review changes" }).click()
  await expect(review).toContainText("Reloader then restarts web")
  await review.getByRole("button", { name: "Save and keep" }).click()
  await expect(review).toBeHidden()
  await expect(editor).toHaveText("kept again")
  await panel(page).getByRole("button", { name: "Up one folder" }).click()
  await row(page, "package.json").click({ button: "right" })
  await item(page, "Restore the original file").click()
  const restore = dialog(page, "Restore the original file")
  await restore.getByRole("button", { name: "Restore the original file" }).click()
  await expect(restore).toBeHidden()
  await expect(async () => {
    await page.goto(`${web}?tab=files&path=/app&file=package.json`)
    await expect(editor).toContainText("node server.js", { timeout: 3000 })
  }).toPass({ timeout: 15000 })
})

test("a stopped service can keep a secret without showing its contents", async ({ page }) => {
  await page.goto("/projects/shop/services/CronJob/nightly-report?tab=files")
  await panel(page).getByRole("button", { name: "New file" }).click()
  const path = page.getByRole("textbox", { name: "Path", exact: true })
  await path.fill("/app/token")
  await path.press("Enter")
  await page.getByRole("textbox", { name: "Contents of token" }).fill("keep-me-private")
  await page.getByRole("button", { name: "More ways to save" }).press("Enter")
  await expect(page.getByRole("menuitem", { name: /Save and keep/ })).toBeVisible()
  await expect(page.getByRole("menuitem", { name: /Change only this replica/ })).toHaveCount(0)
  await page.keyboard.press("End")
  await page.keyboard.press("Enter")
  const review = dialog(page, "Keep /app/token")
  await expect(review).toContainText(
    "Files in the image can't be read while the service is stopped",
  )
  await expect(review).toContainText("You can delete the file in Files")
  await expect(review).not.toContainText("keep-me-private")
  await review.getByRole("button", { name: "Save as a secret" }).click()
  await expect(panel(page).getByText("/app/token", { exact: true })).toBeVisible()
  await panel(page).getByRole("button", { name: "Delete", exact: true }).click()
  await expect(dialog(page, "Delete")).toContainText("/app/token")
})

test("a new binary file is kept byte for byte", async ({ page }) => {
  await page.goto("/projects/shop/services/CronJob/nightly-report?tab=files")
  await panel(page).getByRole("button", { name: "New file" }).click()
  const path = page.getByRole("textbox", { name: "Path", exact: true })
  await path.fill("/app/data.bin")
  await path.press("Enter")
  const picker = page.getByRole("dialog").locator('input[type="file"]')
  const upload = (buffer: Buffer) =>
    picker.setInputFiles({ name: "data.bin", mimeType: "application/octet-stream", buffer })
  const save = page.getByRole("button", { name: "Save and keep", exact: true })
  await upload(Buffer.alloc(1024 * 1024 + 1))
  await save.click()
  await expect(page.getByRole("dialog")).toContainText("disk")
  await upload(Buffer.from([0, 255, 1]))
  const planned = page.waitForResponse("**/projects/shop/plan")
  await save.click()
  const response = await planned
  expect((await response.json()).objects[0].write.body.binaryData.file).toBe("AP8B")
  await dialog(page, "Keep /app/data.bin").getByRole("button", { name: "Save and keep" }).click()
  await expect(panel(page).getByText("/app/data.bin", { exact: true })).toBeVisible()
})

test("a file is edited in place, and typed text is not lost by leaving", async ({ page }) => {
  await page.goto(`${web}?tab=files&path=/app&file=server.js`)
  const contents = panel(page).getByRole("textbox", { name: "Contents of server.js" })
  const text = `console.log(${Date.now()})`
  await contents.fill(text)
  await page.getByRole("tab", { name: "Overview" }).click()
  const leave = dialog(page, "server.js hasn't been saved")
  await leave.getByRole("button", { name: "Stay" }).click()
  await expect(contents).toHaveText(text)
  await saveOnce(page)
  await expect(said(page, "Saved server.js")).toBeVisible()
  await page.reload()
  await expect(contents).toHaveText(text)
})

test("an edit keeps the Windows line ends of a file, and shows them when Unix ones are there too", async ({
  page,
}) => {
  for (const [name, text, marks, saved] of [
    ["dos.txt", "one\r\ntwo\r\n", 0, "new\r\none\r\ntwo\r\n"],
    ["mixed.txt", "one\ntwo\r\nthree\r\n", 2, "new\none\ntwo\r\nthree\r\n"],
  ] as const) {
    await scratch(page, `${web}?tab=files&path=/tmp`)
    await drop(page, [name], text)
    await row(page, name).dblclick()
    const contents = panel(page).getByRole("textbox", { name: `Contents of ${name}` })
    await expect(contents).toContainText("one")
    await expect(contents.getByLabel("Control character carriage return")).toHaveCount(marks)
    await contents.press("ControlOrMeta+Home")
    await contents.pressSequentially("new\n")
    const url = written(page)
    await saveOnce(page)
    await expect(said(page, `Saved ${name}`)).toBeVisible()
    expect(await (await page.request.get(await url)).text()).toBe(saved)
  }
})

test("what is typed while a file is saved stays", async ({ page }) => {
  const hold = await holding(page)
  await page.goto(`${web}?tab=files&path=/app&file=server.js`)
  const contents = panel(page).getByRole("textbox", { name: "Contents of server.js" })
  const save = panel(page).getByRole("button", { name: "Save and keep" })
  const write = hold()
  const text = `first ${Date.now()}`
  await contents.fill(text)
  await saveOnce(page)
  await expect(save).toBeDisabled()
  await contents.fill(`${text}, then more`)
  write()
  await expect(said(page, "Saved server.js")).toBeVisible()
  await expect(contents).toHaveText(`${text}, then more`)
  await saveOnce(page)
  await expect(save).toHaveCount(0)
  await page.reload()
  await expect(contents).toHaveText(`${text}, then more`)
})

test("what is typed while a save leaves only Windows line ends doubles none of them", async ({
  page,
}) => {
  const hold = await holding(page)
  await scratch(page, `${web}?tab=files&path=/tmp`)
  await drop(page, ["mixed.txt"], "one\ntwo\r\n")
  await row(page, "mixed.txt").dblclick()
  const contents = panel(page).getByRole("textbox", { name: "Contents of mixed.txt" })
  await expect(contents).toContainText("one")
  const write = hold()
  await contents.press("ControlOrMeta+Home")
  for (let i = 0; i < 4; i++) await contents.press("Delete")
  await saveOnce(page)
  await contents.press("ControlOrMeta+End")
  await contents.pressSequentially("three")
  write()
  await expect(said(page, "Saved mixed.txt")).toBeVisible()
  const again = written(page)
  await saveOnce(page)
  await expect(panel(page).getByRole("button", { name: "Save and keep" })).toHaveCount(0)
  expect(await (await page.request.get(await again)).text()).toBe("two\r\nthree")
})

test("saving does not replace a file that someone else changed, however often it is tried", async ({
  page,
}) => {
  const edit = async (tab: Page, text: string) => {
    await tab.goto(`${web}?tab=files&path=/app&file=package.json`)
    await panel(tab)
      .getByRole("textbox", { name: /^Contents/ })
      .fill(text)
  }
  const save = (tab: Page) => panel(tab).getByRole("button", { name: "Save and keep" })
  await edit(page, `mine ${Date.now()}`)
  const other = await page.context().newPage()
  const theirs = `theirs ${Date.now()}`
  await edit(other, theirs)
  await saveOnce(other)
  await expect(said(other, "Saved package.json")).toBeVisible()

  for (let attempt = 0; attempt < 2; attempt++) {
    const read = page.waitForResponse((answer) => answer.url().includes("/preview"))
    await saveOnce(page)
    await read
    await expect(panel(page).getByRole("alert")).toContainText("The file changed")
    await expect(save(page)).toBeEnabled()
  }
  await panel(page).getByRole("button", { name: "Cancel" }).click()
  await expect(panel(page).getByRole("textbox", { name: /^Contents/ })).toHaveText(theirs)
})

test("a config file's file is saved as a reviewed change of the config file", async ({ page }) => {
  await page.goto(`${web}?tab=files&path=/app/config&file=app.yaml`)
  await panel(page)
    .getByRole("textbox", { name: /^Contents/ })
    .fill("theme: dark")
  await panel(page).getByRole("button", { name: "Review changes" }).click()
  const review = dialog(page, /web-files/)
  await expect(review).toContainText("app.yaml")
  await review.getByRole("button", { name: /^Save/ }).click()
  await expect(page.getByText("Applied", { exact: true })).toBeVisible()
  // The text that was applied is no draft any more.
  await expect(panel(page).getByRole("button", { name: "Review changes" })).toHaveCount(0)
  await expect(panel(page).getByRole("textbox", { name: /^Contents/ })).toHaveText("theme: dark")
})

test("a secret's file shows only on request", async ({ page }) => {
  await page.goto(`${web}?tab=files&path=/app/certs&file=client.key`)
  await expect(panel(page).getByText("The contents are hidden")).toBeVisible()
  await expect(panel(page).getByRole("link", { name: /Download/ })).toHaveCount(0)
  await panel(page).getByRole("button", { name: "Show contents" }).last().click()
  await expect(panel(page).getByText("BEGIN DEMO")).toBeVisible()
})

test("an unavailable secret key stays out of the editor after reveal", async ({ page }) => {
  await page.route("**/objects/core/v1/secrets/web-certs", async (route) => {
    const response = await route.fetch()
    const object = await response.json()
    await route.fulfill({ response, json: { ...object, secretData: {} } })
  })
  await page.goto(`${web}?tab=files&path=/app/certs&file=client.key`)
  await expect(panel(page).getByText("The contents are hidden")).toBeVisible()
  await panel(page).getByRole("button", { name: "Show contents" }).last().click()
  await expect(panel(page).getByText(/Couldn’t read the contents or their version/)).toBeVisible()
  await expect(panel(page).getByRole("textbox", { name: /^Contents/ })).toBeHidden()
  await expect(panel(page).getByRole("button", { name: "Review changes" })).toBeHidden()
})

test("restoring the saved text leaves nothing to review", async ({ page }) => {
  await page.goto(`${web}?tab=files&path=/app/config&file=app.yaml`)
  const contents = panel(page).getByRole("textbox", { name: /^Contents/ })
  const review = panel(page).getByRole("button", { name: "Review changes" })
  await contents.press("x")
  await expect(review).toBeEnabled()
  await contents.press("Backspace")
  await expect(review).toBeHidden()
})

test("a secret file keeps the version another editor saved before review", async ({ page }) => {
  const edit = async (tab: Page, value: string) => {
    await tab.goto(`${web}?tab=files&path=/app/certs&file=client.key`)
    await panel(tab).getByRole("button", { name: "Show contents" }).last().click()
    const contents = panel(tab).getByRole("textbox", { name: /^Contents/ })
    await expect(contents).toContainText("BEGIN DEMO")
    await contents.fill(value)
  }
  const review = (tab: Page) => panel(tab).getByRole("button", { name: "Review changes" })
  await edit(page, "first draft")
  const other = await page.context().newPage()
  await edit(other, "saved later")
  await review(other).click()
  const dialogBox = dialog(other, /web-certs/)
  await expect(dialogBox).toContainText("client.key")
  await expect(dialogBox).not.toContainText("saved later")
  await dialogBox.getByRole("button", { name: /^Save/ }).click()
  await expect(other.getByText("Applied", { exact: true })).toBeVisible()
  await review(page).click()
  await expect(page.getByText(/A newer version was saved/).first()).toBeVisible()
  const response = await page.request.get("/api/v1/projects/shop/objects/core/v1/secrets/web-certs")
  expect((await response.json()).secretData["client.key"]).toBe(btoa("saved later"))
})

test("typing on while a secret file is saved leaves edits that can be saved too", async ({
  page,
}) => {
  await page.goto(`${web}?tab=files&path=/app/certs&file=client.key`)
  await panel(page).getByRole("button", { name: "Show contents" }).last().click()
  const contents = panel(page).getByRole("textbox", { name: /^Contents/ })
  const review = panel(page).getByRole("button", { name: "Review changes" })
  await contents.fill("first")
  await review.click()
  let release = () => {}
  const typed = new Promise<void>((resolve) => {
    release = resolve
  })
  await page.route("**/apply", async (route) => {
    await typed
    await route.continue()
  })
  await page.getByRole("dialog").getByRole("button", { name: /^Save/ }).click()
  await contents.fill("first and more")
  let answer = () => {}
  const asked = new Promise<void>((resolve) => {
    answer = resolve
  })
  await page.route("**/objects/core/v1/secrets/web-certs", async (route) => {
    await asked
    await route.continue()
  })
  release()
  await expect(said(page, "Applied")).toBeVisible()
  await expect(review).toBeDisabled()
  await expect(contents).toBeEditable()
  answer()
  await review.click()
  const next = dialog(page, /web-certs/)
  await expect(next).toContainText("client.key")
  await next.getByRole("button", { name: /^Save/ }).click()
  await expect(review).toBeHidden()
  const response = await page.request.get("/api/v1/projects/shop/objects/core/v1/secrets/web-certs")
  expect((await response.json()).secretData["client.key"]).toBe(btoa("first and more"))
})

test("the terminal opens in the folder, with the command still to be sent", async ({ page }) => {
  await page.goto(`${web}?tab=files`)
  await row(page, "public").click({ button: "right" })
  await item(page, "Open in terminal").click()
  await expect(page.getByText(/cd -- '\/app\/public'/).first()).toBeVisible()
})

test("a replica that is not running offers its config files and a running replica", async ({
  page,
}) => {
  await page.goto(
    "/projects/shop/services/Deployment/worker?tab=files&pod=worker-84c2d-w2e5r&path=/app",
  )
  await expect(panel(page).getByText(/^Replica w2e5r isn't running/)).toBeVisible()
  await panel(page)
    .getByRole("button", { name: /^config/ })
    .click()
  const editor = dialog(page, /worker-files/)
  await expect(editor).toContainText("app.yaml")
  await editor.getByRole("button", { name: "Close", exact: true }).click()
  await panel(page).getByRole("button", { name: "View replica h7j6k" }).click()
  await expect(row(page, "server.js")).toBeVisible()
})

test("an image without tar says so, and an empty folder says something else", async ({ page }) => {
  await page.goto("/projects/shop/services/Deployment/error-pages?tab=files")
  await expect(panel(page).getByText("Can't show the files in this image")).toBeVisible()
  await expect(panel(page).getByRole("button", { name: "Add a debug container" })).toBeEnabled()
  await page.goto(`${web}?tab=files&path=/app/node_modules`)
  await expect(panel(page).getByRole("button", { name: "Choose files" })).toBeVisible()
})

test("a database's files open at its disk, and deleting one warns first", async ({ page }) => {
  await page.goto("/projects/shop/databases/mongodb/sessions?tab=files")
  await expect(panel(page).getByRole("button", { name: /^Replica sessions-rs0-0/ })).toBeVisible()
  await expect(panel(page)).toContainText("On disk mongod-data-sessions-rs0-0")
  await row(page, "index-1.wt").click()
  await page.keyboard.press("Delete")
  const asked = dialog(page, "Delete index-1.wt")
  await expect(asked).toContainText("The database is using these files")
  await asked.getByRole("button", { name: "Cancel" }).click()
  await expect(row(page, "index-1.wt")).toBeVisible()
})

test("a bucket has the same files, and its folders cannot be moved", async ({ page }) => {
  const folder = await scratch(
    page,
    `${store}?tab=files&bucket=uploads&prefix=exports/`,
    "a.csv",
    "b.csv",
  )
  await row(page, "a.csv").click()
  await page.keyboard.press("F2")
  await page.getByRole("textbox", { name: "New name" }).fill("c.csv")
  await page.keyboard.press("Enter")
  await expect(row(page, "c.csv")).toBeVisible()
  await expect(row(page, "a.csv")).toHaveCount(0)

  await panel(page).getByRole("button", { name: "Up one folder" }).click()
  await row(page, folder).click({ button: "right" })
  await expect(item(page, "Cut")).toHaveCount(0)
  await expect(item(page, "Rename")).toHaveCount(0)
  await item(page, "Delete").click()
  const asked = dialog(page, `Delete ${folder}`)
  await expect(asked).toContainText(/The \d+ files inside \(.+\) are deleted too/)
  await asked.getByRole("button", { name: "Delete", exact: true }).click()
  await expect(row(page, folder)).toHaveCount(0)
})

test("a bucket's folder of more than one page loads the rest on request", async ({ page }) => {
  await page.goto(`${store}?tab=files&bucket=products`)
  await expect(row(page, "0001.png")).toBeVisible()
  await expect(row(page, "1340.png")).toHaveCount(0)
  await drop(page, ["1340.png"])
  await dialog(page, "1340.png is already here").getByRole("button", { name: "Skip" }).click()
  await panel(page).getByRole("button", { name: "Load more" }).click()
  await expect(row(page, "1340.png")).toBeAttached()
  await expect(panel(page).getByRole("button", { name: "Load more" })).toHaveCount(0)
})

test.describe("on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true })

  test("a tap opens, and the places are in a menu", async ({ page }) => {
    await page.goto(`${web}?tab=files`)
    await row(page, "public").tap()
    await expect(row(page, "index.html")).toBeVisible()
    await panel(page).getByRole("button", { name: "Places" }).tap()
    await page.getByRole("menuitem", { name: /^config/ }).tap()
    await expect(row(page, "app.yaml")).toBeVisible()
    await row(page, "app.yaml").getByRole("button", { name: "Actions for app.yaml" }).tap()
    await expect(item(page, "Copy path")).toBeVisible()
  })

  test("a long press opens the menu, and does not open the entry", async ({ page }) => {
    await page.goto(`${web}?tab=files`)
    const box = await row(page, "public").boundingBox()
    if (!box) throw new Error("the row is not on the page")
    const client = await page.context().newCDPSession(page)
    const touchPoints = [{ x: box.x + 60, y: box.y + box.height / 2 }]
    await client.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints })
    await expect(item(page, "Rename")).toBeVisible()
    await client.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] })
    await expect(item(page, "Rename")).toBeVisible()
    await expect(row(page, "public")).toBeAttached()
  })
})

test("a replica or a bucket in the address that is gone is not replaced by another", async ({
  page,
}) => {
  await page.goto(`${web}?tab=files&pod=web-gone&path=/etc`)
  await expect(panel(page)).toContainText("This replica is gone")
  await expect(list(page)).toBeHidden()
  await panel(page).getByRole("button", { name: "Choose a replica" }).click()
  await page.getByRole("menuitem").first().click()
  await expect(path(page)).toContainText("etc")

  await page.goto(`${store}?tab=files&bucket=gone`)
  await expect(panel(page)).toContainText("The bucket gone is gone")
  await expect(list(page)).toBeHidden()
})

test("an unread bucket list does not mean there are no buckets or that the requested one is gone", async ({
  page,
}) => {
  let partial = false
  let kind = "Bucket"
  await page.route("**/api/v1/projects/lab/object-storage", async (route) => {
    const response = await route.fetch()
    const body = await response.json()
    const files = body.items.find((item: { name: string }) => item.name === "files")
    files.errors = [
      { code: 422, reason: "Invalid", message: "Could not decode", details: { kind } },
    ]
    files.buckets = partial
      ? files.buckets.filter((b: { s3Name: string }) => b.s3Name === "uploads")
      : []
    await route.fulfill({ response, json: body })
  })
  const unread = "Couldn't read some buckets"
  await page.goto(store)
  await expect(page.getByRole("region", { name: "Buckets", exact: true })).toContainText(unread)
  await page.goto(`${store}?tab=files`)
  await expect(panel(page)).toContainText(unread)
  partial = true
  await page.goto(`${store}?tab=files&bucket=products`)
  await expect(panel(page)).toContainText(unread)
  await expect(panel(page)).not.toContainText("is gone")
  kind = "S3Credentials"
  await page.goto(`${store}?tab=files&bucket=uploads`)
  await expect(list(page)).toBeVisible()
})

test("a bucket can report its size and its objects independently", async ({ page }) => {
  await page.route("**/api/v1/projects/lab/object-storage", async (route) => {
    const response = await route.fetch()
    const body = await response.json()
    const files = body.items.find((item: { name: string }) => item.name === "files")
    const bucket = files.buckets[0]
    files.buckets = [{ usedBytes: 1048576 }, { objects: 1 }, { usedBytes: 0, objects: 0 }, {}].map(
      (usage, i) => ({
        ...bucket,
        name: `bucket-${i}`,
        s3Name: `bucket-${i}`,
        usedBytes: null,
        objects: null,
        ...usage,
      }),
    )
    await route.fulfill({ response, json: body })
  })
  await page.goto(store)
  const buckets = page.getByRole("region", { name: "Buckets", exact: true })
  const row = (name: string) => buckets.getByRole("listitem").filter({ hasText: name })
  await expect(row("bucket-0").getByText("1 MiB", { exact: true })).toBeVisible()
  await expect(row("bucket-1")).toContainText("1 object")
  await expect(row("bucket-2")).toContainText("0 MiB, 0 objects")
  await expect(row("bucket-3")).toContainText("Not counted yet")
})
