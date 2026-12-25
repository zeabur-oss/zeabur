import { answer, change } from "../api.ts"
import { expect, test } from "../fixtures.ts"

test("the account card's lines share one left edge", async ({ page }) => {
  await answer(page, "getSession", [], { signsIn: true })
  await answer(page, "getWhoAmI", [], {
    username: "zeabur:ada.lovelace.with.a.rather.long.address@example.com",
    displayName: "ada.lovelace.with.a.rather.long.address@example.com",
    groups: ["system:authenticated"],
    member: true,
    admin: false,
  })
  await change(page, "getCluster", [], (cluster) => ({
    ...cluster,
    name: "zeabur-l2",
    nameSource: "install" as const,
    kubernetesVersion: "v1.36.5+k3s1",
  }))
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.goto("/")
  const card = page
    .getByRole("navigation", { name: "Main" })
    .locator('button:has([data-slot="avatar"])')
  await expect(card).toContainText("zeabur-l2")
  await expect(card.getByTitle(/Name from the installation/)).toContainText("zeabur-l2")
  await expect(card).toContainText("ada.lovelace")
  await expect(card).not.toContainText("zeabur:")
  await expect(card.locator('[data-slot="avatar"]')).toContainText("AD")
  const lefts = await card.evaluate((chip) => {
    const column = chip.querySelector(":scope > span.flex-col")
    return [...(column?.children ?? [])].map((line) =>
      Math.round(line.getBoundingClientRect().left),
    )
  })
  expect(lefts.length).toBeGreaterThan(1)
  expect(new Set(lefts).size, JSON.stringify(lefts)).toBe(1)
  const widths = await card.evaluate((chip) =>
    [...(chip.querySelector(":scope > span.flex-col")?.children ?? [])].map(
      (line) => line.getBoundingClientRect().width,
    ),
  )
  for (const width of widths) expect(width).toBeGreaterThan(40)
})
