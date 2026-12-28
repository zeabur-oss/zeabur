import type { Page } from "@/api/pages"

export type { Page }

/** The pages under the Cluster area. */
export const clusterPages: Page[] = [
  "overview",
  "events",
  "backups",
  "notifications",
  "githubApp",
  "components",
]

/** Routes closed as a whole. A Cluster page is not one: it keeps its tabs and names the missing
 * right in place. */
const pagesByRoute: Record<string, Page[]> = {
  "/members": ["members"],
  "/members/tokens": ["members"],
  "/members/apps": ["members"],
  "/projects/$project/settings/members": ["members"],
}

/** The pages any of which opens `route`; none for a route that is not only for administrators. */
export const pagesOfRoute = (route: string): Page[] | undefined => pagesByRoute[route]

/** An answer that is not yet known, or failed, counts as no. */
export type Answers = Partial<Record<Page, boolean>>

/** Whether any of `pages` is open. */
export const anyOpen = (answers: Answers, pages: Page[]): boolean =>
  pages.some((page) => answers[page] === true)
