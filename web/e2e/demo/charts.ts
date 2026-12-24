import type { Page } from "@playwright/test"

import { expect } from "../fixtures"

/** Waits for the lines of every chart. A chart that appears clears the tooltips of the others. */
export async function drawn(page: Page) {
  for (const name of ["Requests", "Error rate", "Response time", "CPU", "Memory"])
    await expect(
      page.getByRole("region", { name, exact: true }).locator(".recharts-line-curve").first(),
    ).toBeVisible()
}
