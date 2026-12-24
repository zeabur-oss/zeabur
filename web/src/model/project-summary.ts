// The rows at the top of a project's settings: what each part of the project comes to, in one line.
import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { isNotInstalled, isRefused } from "@/lib/status"
import { storageTotals, type StorageRow } from "@/model/database-parts"
import type { Domain, Health } from "@/model/service"

type Status = Schemas.Status
export type Unread = "refused" | "failed"

export interface SummaryLine {
  text: string
  /** Set when something in the part is wrong. */
  health?: Health
}

/** Why something did not read. A component that is not installed has nothing to read. */
export function unreadOf(errors: readonly (Status | null | undefined)[]): Unread | undefined {
  const failed = errors.filter((error) => error && !isNotInstalled(error))
  if (failed.length === 0) return undefined
  return failed.some(isRefused) ? "refused" : "failed"
}

export const unreadLine = (t: Translate, unread: Unread): SummaryLine => ({
  text: t(`projectSummary.${unread}`),
})

/** What is known, and that more could not be read. With nothing known, only that. */
function lineOf(
  t: Translate,
  known: (string | undefined)[],
  { unread, none, health }: { unread?: Unread; none: string; health?: Health },
): SummaryLine {
  const facts = known.filter((fact) => fact !== undefined)
  if (facts.length === 0) return unread ? unreadLine(t, unread) : { text: none }
  return {
    text: [...facts, ...(unread ? [t(`projectSummary.some.${unread}`)] : [])].join(t("common.sep")),
    ...(health ? { health } : {}),
  }
}

const counted = (n: number, write: (n: number) => string) => (n > 0 ? write(n) : undefined)

export function domainsLine(
  t: Translate,
  domains: readonly Domain[],
  unread?: Unread,
): SummaryLine {
  const insecure = domains.filter((d) => d.https === false).length
  return lineOf(
    t,
    [
      counted(domains.length, (n) => t("projectSummary.domains", n)),
      counted(insecure, (n) => t("domains.withoutHttps", n)),
    ],
    { unread, none: t("projectSummary.domains.none"), health: insecure > 0 ? "warn" : undefined },
  )
}

/** `usersUnread`: the services or the databases were not all read, so a disk without a user may
 * have one. */
export function disksLine(
  t: Translate,
  rows: readonly StorageRow[],
  size: (bytes: number) => string,
  { unread, usersUnread }: { unread?: Unread; usersUnread: boolean },
): SummaryLine {
  const { count, bytes, complete, unused } = storageTotals(rows)
  const total =
    bytes === undefined
      ? counted(count, (n) => t("projectSummary.disks", n))
      : t(
          complete && !unread ? "projectSummary.disks.total" : "projectSummary.disks.atLeast",
          size(bytes),
        )
  return lineOf(
    t,
    [total, usersUnread ? undefined : counted(unused, (n) => t("resource.unusedCount", n))],
    { unread, none: t("projectSummary.disks.none") },
  )
}

export function backupsLine(t: Translate, backups: Schemas.ProjectBackups): SummaryLine {
  const targets = backups.coverage.filter((c) => c.target.kind !== "namespace")
  const scheduled = targets.filter((c) => c.scheduledBy.length > 0).length
  const failing =
    targets.filter((c) => c.state === "failing").length ||
    backups.coverage.filter((c) => c.state === "failing").length
  const unread = unreadOf([
    ...backups.errors,
    ...backups.providers.map((p) => p.error),
    ...backups.coverage.flatMap((c) => c.errors),
  ])
  const missing = scheduled < targets.length
  const schedules =
    scheduled > 0
      ? t("projectSummary.backups", scheduled, targets.length)
      : unread || targets.length === 0
        ? undefined
        : backups.providers.every((p) => p.error)
          ? t("projectSummary.backups.noTool")
          : t("projectSummary.backups.unscheduled", targets.length)
  return lineOf(t, [schedules, counted(failing, (n) => t("backups.failingCount", n))], {
    unread,
    none: t("projectSummary.backups.none"),
    health: failing > 0 ? "fail" : missing && !unread ? "warn" : undefined,
  })
}

/** Warnings and crashes: a service's status and Needs attention already say them. */
export const isTrouble = (entry: Schemas.TimelineEntry) =>
  entry.kind === "warning" || entry.kind === "termination"

export function changesLine(
  t: Translate,
  timeline: Schemas.Timeline,
  ago: (iso: string) => string,
): SummaryLine {
  const last = timeline.items.find((entry) => !isTrouble(entry))
  return lineOf(
    t,
    [
      last &&
        t(
          last.kind === "release" ? "projectSummary.changes.release" : "projectSummary.changes",
          last.workload.name,
          ago(last.at),
        ),
    ],
    { unread: unreadOf(timeline.errors), none: t("projectSummary.changes.none") },
  )
}

export const suggestionsLine = (t: Translate, n: number, unread?: Unread): SummaryLine =>
  lineOf(t, [counted(n, (i) => t("projectSummary.suggestions", i))], {
    unread,
    none: t("projectSummary.suggestions.none"),
  })

/** A list that names what it could not read. */
export interface PartialList<Item> {
  items: Item[]
  error?: Status | null
  errors: Status[]
}

/** The line of a part that most projects do not have: none when there is nothing and all of it
 * was read. */
export function optionalLine<Item>(
  t: Translate,
  { items, error, errors }: PartialList<Item>,
  { count, health }: { count: (items: Item[]) => number; health?: Health },
): SummaryLine | undefined {
  const unread = unreadOf([error, ...errors])
  if (items.length === 0) return unread && unreadLine(t, unread)
  return lineOf(t, [t("projectSummary.count", count(items))], { none: "", unread, health })
}
