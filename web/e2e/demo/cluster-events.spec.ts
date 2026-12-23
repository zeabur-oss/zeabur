import { expect, test } from "../fixtures"

test("the cluster's events start with warnings, and filters stay in the address", async ({
  page,
}) => {
  await page.goto("/cluster/events")
  const main = page.getByRole("main")
  await expect(main).toContainText("BackOff")
  await expect(main).not.toContainText("SawCompletedJob")

  await page.getByRole("button", { name: "All", exact: true }).click()
  await expect(main).toContainText("SawCompletedJob")

  await page.getByRole("searchbox", { name: "Search names and messages" }).fill("multi-attach")
  await expect(page).toHaveURL(/q=multi-attach/)
  await expect(main).toContainText("FailedAttachVolume")
  await expect(main).not.toContainText("SawCompletedJob")

  await page.reload()
  await expect(page.getByRole("searchbox", { name: "Search names and messages" })).toHaveValue(
    "multi-attach",
  )
  await expect(main).not.toContainText("SawCompletedJob")
})

test("an event links to its service, and an empty list says how long events are kept", async ({
  page,
}) => {
  await page.goto("/cluster/events?namespace=shop&reason=Unhealthy")
  await expect(page.getByRole("link", { name: "worker", exact: true })).toHaveAttribute(
    "href",
    /\/projects\/shop\/services\/Deployment\/worker/,
  )

  await page.goto("/cluster/events?reason=Nothing")
  const main = page.getByRole("main")
  await expect(main).toContainText("one hour by default")
  await page.getByRole("button", { name: "Clear filters" }).click()
  await expect(main).toContainText("BackOff")
})

test("only Refresh reads the events again", async ({ page }) => {
  let reads = 0
  page.on("request", (request) => {
    if (request.method() === "GET" && request.url().includes("/api/v1/cluster/events")) reads += 1
  })
  await page.goto("/cluster/events")
  await expect(page.getByRole("main")).toContainText("BackOff")
  const before = reads
  await page.getByRole("button", { name: "Refresh", exact: true }).click()
  await expect.poll(() => reads).toBe(before + 1)
})
