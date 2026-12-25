import type { Page } from "@playwright/test"

/** Answers 403 to `path`, to the check of whether the page opens as well as to its read. */
export const refusePath = (page: Page, path: string) =>
  page.route(`**/api/v1/${path}`, (route) =>
    route.fulfill({
      status: 403,
      contentType: "application/problem+json",
      json: { title: "Forbidden", status: 403 },
    }),
  )
