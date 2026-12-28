import type { Page } from "@playwright/test"

import { change } from "../api"
import { expect, test } from "../fixtures"

async function open(page: Page, place: string) {
  await page.goto(`/projects/${place}?tab=settings`)
  return page.locator("#security")
}

/** The changes that the review asks the server to plan. */
async function review(page: Page, op = "startCommand") {
  const asked = page.waitForRequest(
    (request) => request.url().endsWith("/plan") && request.postDataJSON().changes[0].op === op,
  )
  await page
    .locator("[data-slot=draft-bar]")
    .getByRole("button", { name: "Details", exact: true })
    .click()
  return { sent: (await asked).postDataJSON().changes, dialog: page.getByRole("dialog") }
}

async function save(page: Page, name = "Save start command") {
  const dialog = page.getByRole("dialog")
  await dialog.getByRole("button", { name }).click()
  await expect(dialog).toBeHidden()
}

test("a start command is typed, changed, and given back to the image", async ({ page }) => {
  test.slow()
  let read = 0
  await page.route("**/images/inspect", (route) => {
    read += 1
    return route.fallback()
  })
  const row = await open(page, "lab/services/Deployment/editor")
  await expect(row).toContainText("The image's own command")
  expect(read).toBe(0)

  await row.getByRole("button", { name: "Edit Start command" }).click()
  const drawer = page.getByRole("dialog", { name: "Start command" })
  await expect(drawer).toContainText("docker-entrypoint.sh node server.js")
  await expect(row).not.toContainText("docker-entrypoint.sh")
  const script = 'set -e\nnpm run migrate -- --at "$(date)"\nexec npm start'
  await drawer.getByRole("textbox", { name: "Command" }).fill(script)
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  const typed = await review(page)
  expect(typed.sent).toMatchObject([{ op: "startCommand", set: { type: "shell", line: script } }])
  await expect(typed.dialog).toContainText("editor starts with this shell command.")
  await expect(typed.dialog.getByLabel("Start command")).toContainText("exec npm start")
  await expect(typed.dialog).not.toContainText("allows all replicas to stop")
  await expect(typed.dialog).toContainText("is down until you change it back")
  await save(page)
  await page.reload()
  await expect(row).toContainText("exec npm start")

  await row.getByRole("button", { name: "Edit Start command" }).click()
  await expect(drawer.getByRole("textbox", { name: "Command" })).toHaveValue(script)
  await drawer.getByRole("combobox", { name: "Command type" }).click()
  await page.getByRole("option", { name: "Program and arguments" }).click()
  await drawer.getByRole("textbox", { name: "Program" }).fill("node server.js")
  const args = drawer.getByRole("textbox", { name: "Arguments" })
  await args.fill("--title 'My shop")
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  await expect(args).toHaveAccessibleDescription(/A quotation mark is missing\./)
  await args.fill("--title 'My shop' --port $(PORT)")
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  const quoted = await review(page)
  expect(quoted.sent[0].set).toEqual({
    type: "program",
    command: ["node", "server.js"],
    args: ["--title", "My shop", "--port", "$(PORT)"],
  })
  await save(page)
  await page.reload()
  await expect(row).toContainText("node server.js --title 'My shop' --port $(PORT)")

  await row.getByRole("button", { name: "Edit Start command" }).click()
  await drawer.getByRole("button", { name: "Use the image's own command" }).click()
  await expect(drawer).toContainText("Runs the image's own command.")
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  const own = await review(page)
  expect(own.sent[0].set).toBeUndefined()
  await expect(own.dialog).toContainText("editor runs its image's own command.")
  await expect(own.dialog.getByLabel("Start command")).toContainText(
    "removedProgram: node server.js",
  )
  await save(page)
  await page.reload()
  await expect(row).toContainText("The image's own command")
})

test("a start command that Helm manages is shown and not offered to change", async ({ page }) => {
  await change(page, "getProject", ["shop"], (project) => ({
    ...project,
    services: project.services.map((service) =>
      service.name === "web"
        ? {
            ...service,
            provenance: { tool: "Helm" as const },
            containers: service.containers.map((container) => ({
              ...container,
              startCommand: { type: "program" as const, args: ["--listen", "0.0.0.0"] },
            })),
          }
        : service,
    ),
  }))
  const row = await open(page, "shop/services/Deployment/web")
  await expect(row).toContainText("The image's start program with these arguments")
  await expect(row).toContainText("--listen 0.0.0.0")
  await expect(row.getByRole("button", { name: "Edit Start command" })).toHaveCount(0)
})

test("who may not change services reads the start command", async ({ page }) => {
  await change(page, "getProjectNamespace", ["shop"], (now) => ({ ...now, readOnly: true }))
  const row = await open(page, "shop/services/Deployment/web")
  await expect(row).toContainText("The image's own command")
  await expect(row.getByRole("button", { name: "Edit Start command" })).toHaveCount(0)
})

test("a scheduled task goes back to its image's own command, and gets one again", async ({
  page,
}) => {
  await page.goto("/projects/shop/services/CronJob/nightly-report?tab=settings")
  const row = page.locator("#schedule")
  const drawer = page.getByRole("dialog", { name: "Schedule" })
  const edit = row.getByRole("button", { name: "Edit Schedule" })
  await edit.click()
  await drawer.getByRole("textbox", { name: "Arguments" }).fill("")
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  const own = await review(page, "editTask")
  expect(own.sent[0].command).toEqual({ type: "program" })
  await expect(own.dialog.getByLabel("Start command")).toContainText("report --yesterday")
  await save(page, "Save schedule")
  await page.reload()
  await expect(row).toContainText("The image's own command")

  await edit.click()
  await expect(drawer.getByRole("textbox", { name: "Command" })).toHaveValue("")
  await drawer.getByRole("textbox", { name: "Command" }).fill("npm run report")
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  const typed = await review(page, "editTask")
  expect(typed.sent[0].command).toEqual({ type: "shell", line: "npm run report" })
})

test("a new scheduled task takes a script", async ({ page }) => {
  await page.goto("/projects/shop/services/Deployment/api?tab=settings#tasks")
  await page.locator("#tasks").getByRole("button", { name: "Add scheduled task" }).click()
  const drawer = page.getByRole("dialog")
  await drawer.getByRole("textbox", { name: "Command" }).fill('echo "$(date)"\nnpm run cleanup')
  const response = page.waitForResponse("**/plan")
  await drawer.getByRole("button", { name: "Review changes" }).click()
  expect((await response).request().postDataJSON().changes[0].command).toEqual({
    type: "shell",
    line: 'echo "$(date)"\nnpm run cleanup',
  })
})

test("a new service from an image starts with the command typed for it", async ({ page }) => {
  await page.goto("/projects/shop/create/image")
  await page.getByRole("textbox", { name: "Image" }).fill("ghcr.io/acme/web")
  await page.getByText("More settings").click()
  await expect(page.getByRole("combobox", { name: "Start command" })).toBeVisible()
  await page.getByRole("textbox", { name: "Command" }).fill("npm run migrate && npm start")
  const planned = page.waitForRequest("**/plan")
  await page.getByRole("button", { name: "Deploy" }).click()
  expect((await planned).postDataJSON().changes[0].startCommand).toEqual({
    type: "shell",
    line: "npm run migrate && npm start",
  })
})
