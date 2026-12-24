import { expect, openReplicas, test } from "../fixtures"

const worker = "/projects/shop/services/Deployment/worker"

test("the header lists the replicas on any tab, the one in trouble first", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(`${worker}?tab=variables`)
  await page.getByRole("button", { name: "1 of 2 replicas ready" }).focus()
  await page.keyboard.press("Enter")
  const rows = page.getByRole("dialog", { name: "Replicas" }).getByRole("listitem")
  await expect(rows).toHaveCount(2)
  await expect(rows.first()).toContainText("Keeps crashing")
  await expect(rows.first()).toContainText(/Restarted 14 times, last .* after exit code 2/)
  await expect(rows.first().getByRole("button", { name: /^Terminal of / })).toHaveCount(0)
  await expect(rows.last()).toContainText("near its limit")
  await expect(rows.last()).toContainText("because it went over its memory limit")
  await expect(rows.last().getByRole("button", { name: /^Terminal of / })).toBeEnabled()
})

test("a restarted replica leads to the logs from before the restart", async ({ page }) => {
  await page.goto(worker)
  const crashing = (await openReplicas(page)).getByRole("listitem").first()
  await crashing.getByRole("link", { name: "Logs from before the restart" }).click()
  await expect(page).toHaveURL(/tab=logs.*previous=true/)
  await expect(page.getByRole("button", { name: "Previous" })).toHaveAttribute(
    "aria-pressed",
    "true",
  )
})

test("the logs from before a restart lead back to the current run, not to the history", async ({
  page,
}) => {
  const history = page.getByRole("button", { name: "History" })
  const previous = page.getByRole("button", { name: "Previous" })
  await page.goto(`${worker}?tab=logs`)
  await history.click()
  await expect(previous).toBeHidden()
  const crashing = (await openReplicas(page)).getByRole("listitem").first()
  await crashing.getByRole("link", { name: "Logs from before the restart" }).click()
  await previous.click()
  await expect(previous).toHaveAttribute("aria-pressed", "false")
  await expect(history).toHaveAttribute("aria-pressed", "false")
  await previous.click()
  await history.click()
  await expect(history).toHaveAttribute("aria-pressed", "true")
})

test("one replica can be restarted from its menu, after a review", async ({ page }) => {
  await page.goto(worker)
  const healthy = (await openReplicas(page)).getByRole("listitem").last()
  await healthy.getByRole("button", { name: /^More for / }).click()
  await expect(page.getByRole("menuitem")).toHaveText([
    "Restart replica",
    "Copy full name",
    "View YAML",
  ])
  await page.getByRole("menuitem", { name: "Restart replica" }).click()
  const plan = page.getByRole("dialog", { name: /^Restart replica / })
  await expect(plan).toContainText("starts a new replica in place of")
})
