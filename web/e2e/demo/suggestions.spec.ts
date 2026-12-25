import { refuse } from "../api"
import { expect, test } from "../fixtures"

// What the services of `shop` lack: one row per setting, whatever the number of services.

const suggestions = "/projects/shop/suggestions"

test("one setting several services lack is one row, and one confirmation sets it for all", async ({
  page,
}) => {
  await page.goto("/projects/shop")
  await page
    .getByRole("region", { name: "Needs attention" })
    .getByRole("link", { name: "View suggestions" })
    .click()
  await expect(page).toHaveURL(/\/projects\/shop\/suggestions/)
  await expect(page.getByRole("link", { name: "Overview" }).first()).toHaveAttribute(
    "aria-current",
    "page",
  )

  const row = page
    .getByRole("region", { name: "Avoid an outage" })
    .getByRole("listitem")
    .filter({ hasText: "nightly-report and db have no memory limit" })
  await row.getByRole("button", { name: "Set limits" }).click()
  const drawer = page.getByRole("dialog", { name: "Set memory limits" })
  const schedule = drawer.getByRole("checkbox", { name: /^nightly-report/ })
  await expect(schedule).toBeChecked()
  await expect(drawer.getByRole("button", { name: "Apply to 2 services" })).toBeEnabled()

  // Room for twice what it uses now; the schedule has no replica to measure.
  await expect(drawer.getByText("Uses 190 MiB now")).toBeVisible()
  await expect(
    drawer.getByRole("textbox", { name: "Memory limit of db / backup-agent" }),
  ).toHaveValue("384")

  const effects = drawer.getByRole("region", { name: "What happens when you apply it" })
  await expect(effects).toContainText("The next run of nightly-report uses it")
  await expect(effects).toContainText("db may be down for a short time")

  const limit = drawer.getByRole("textbox", { name: /^Memory limit of nightly-report/ })
  await limit.fill("half")
  await expect(drawer.getByRole("alert")).toHaveText("Enter a whole number of MiB.")
  await expect(drawer.getByRole("button", { name: "Apply to 2 services" })).toBeDisabled()
  await limit.fill("512")
  await schedule.click()
  await expect(drawer.getByRole("button", { name: "Apply to 1 service" })).toBeEnabled()
  await expect(effects).not.toContainText("nightly-report")
  await schedule.click()

  await drawer.getByRole("button", { name: "Apply to 2 services" }).click()
  await expect(drawer).toHaveCount(0)
  await expect(page.getByText("no memory limit")).toHaveCount(0)
})

test("a skipped suggestion leaves the count for everyone until it is restored", async ({
  page,
}) => {
  await page.goto(suggestions)
  const title = "web and worker don't see changes to their config files"
  const outage = page.getByRole("region", { name: "Avoid an outage" })
  const skipped = page.getByRole("region", { name: "Skipped" })
  await expect(outage).toContainText(title)

  await page.getByRole("button", { name: `More actions for “${title}”` }).click()
  await page.getByRole("menuitem", { name: "Skip" }).click()
  await expect(skipped).toContainText(title)
  await expect(outage).not.toContainText(title)
  await page.reload()
  await expect(skipped).toContainText(title)

  await skipped
    .getByRole("listitem")
    .filter({ hasText: title })
    .getByRole("button", { name: "Restore" })
    .click()
  await expect(outage).toContainText(title)
  await expect(skipped).toHaveCount(0)
})

test("a skip that the server refuses says why, and the suggestion stays", async ({ page }) => {
  await refuse(page, "planProject", ["shop", { changes: [] }], {
    type: "/problems/policy-denied",
    title: "A policy in the cluster refused this",
    status: 403,
    detail: 'admission webhook "labels.example.com" denied the request',
    fix: "Change what it names, or ask whoever runs the policy.",
    kind: "policy-denied",
    summary: { key: "problem.summary.policy-denied", params: { name: "shop" } },
  })
  await page.goto(suggestions)
  const title = "web and worker don't see changes to their config files"
  await page.getByRole("button", { name: `More actions for “${title}”` }).click()
  await page.getByRole("menuitem", { name: "Skip" }).click()
  const refusal = page.getByRole("main").getByRole("alert")
  await expect(refusal).toContainText("policy")
  await expect(refusal).toBeInViewport()
  await expect(page.getByRole("region", { name: "Avoid an outage" })).toContainText(title)
})

test("a suggestion Zeabur can't apply says what to change, and links to the YAML", async ({
  page,
}) => {
  await page.goto(suggestions)
  await page
    .getByRole("listitem")
    .filter({ hasText: "db doesn't keep data on a disk" })
    .getByRole("button", { name: "View" })
    .click()
  const drawer = page.getByRole("dialog")
  await drawer.getByRole("link", { name: "Edit YAML" }).click()
  await expect(page.getByRole("textbox", { name: "YAML of StatefulSet/db" })).toBeVisible()
  await expect(page.getByRole("navigation", { name: "Objects of db" })).toBeVisible()
})
