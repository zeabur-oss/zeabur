// What Home says first, and the order of its list. The server concludes what is a problem and how
// bad it is; Home only puts what stops a service before the rest.
import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { loadedValue } from "@/lib/status"
import { servicesIn } from "@/model/project"
import { healthRank, type Health } from "@/model/service"

/** A problem of the server's list, or something else a person has to act on. */
export type HomeRow<Item> = { key: string; health: Health } & (
  | { problem: Schemas.ListedProblem }
  | { item: Item }
)

/** What stops a service first, in the server's order, then the rest, worst first. */
export function homeRows<Item extends { key: string; health: Health }>(
  problems: readonly Schemas.ListedProblem[],
  items: readonly Item[],
): { list: HomeRow<Item>[]; stopping: number } {
  const listed = problems.map((problem) => ({
    key: problem.id,
    health: problem.diagnosis.severity,
    problem,
  }))
  const stopping = listed.filter((row) => row.health === "fail")
  const others: HomeRow<Item>[] = [
    ...listed.filter((row) => row.health !== "fail"),
    ...items.map((item) => ({ key: item.key, health: item.health, item })),
  ]
  return {
    list: [...stopping, ...others.toSorted((a, b) => healthRank[a.health] - healthRank[b.health])],
    stopping: stopping.length,
  }
}

/** Whether a read failed for another reason than the person's rights: what they may not read is
 * not theirs to act on. */
export const failedReads = (errors: readonly Schemas.Status[] = []): boolean =>
  errors.some((error) => error.code !== 403)

export function uncheckedProjects(
  projects: readonly Schemas.ProjectSummary[],
  unchecked: readonly string[] = [],
) {
  const names = new Set(unchecked)
  for (const { name, workloads } of projects) {
    if (workloads && failedReads("error" in workloads ? [workloads.error] : workloads.errors))
      names.add(name)
  }
  return [...names]
}

export interface HomeFacts {
  /** How many problems stop a service. */
  stopping: number
  /** How many other things need attention. */
  others: number
  /** Projects that could not be read, or not all of them. */
  unchecked: string[]
  /** Sources missing from the problem list. */
  partial: string[]
}

/** The line under the title. */
export function homeState(
  t: Translate,
  projects: readonly Schemas.ProjectSummary[],
  { stopping, others, unchecked, partial }: HomeFacts,
): { text: string; health: Health } {
  if (stopping + others > 0)
    return {
      text: t("home.state.problems", stopping, others),
      health: stopping > 0 ? "fail" : "warn",
    }
  if (unchecked.length > 0)
    return { text: t("home.state.unchecked", unchecked.length), health: "warn" }
  if (partial.length)
    return { text: t("problems.unchecked", t("common.list", partial)), health: "warn" }
  if (projects.length === 0) return { text: t("home.state.empty"), health: "idle" }
  const rolling = projects.flatMap(servicesIn).filter((s) => s.health === "progress").length
  if (rolling > 0) return { text: t("home.state.rolling", rolling), health: "progress" }
  const running = projects.reduce((n, p) => n + (loadedValue(p.workloads)?.health.services ?? 0), 0)
  return { text: t("home.state.fine", running, projects.length), health: "ok" }
}

/** What the page adds about its reads. Alone, a partial read is the line under the title. */
export const uncheckedNotes = ({ stopping, others, unchecked, partial }: HomeFacts) => ({
  projects: unchecked,
  partial: stopping + others + unchecked.length > 0 ? partial : [],
})
