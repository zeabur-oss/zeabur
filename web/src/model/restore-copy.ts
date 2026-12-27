// A project restored from a Velero backup, and what comes after it.
import type { Schemas } from "@/api/client"

type Project = { name: string; adopted?: boolean; system?: boolean }

type Restore = Pick<Schemas.VeleroRestore, "backup" | "namespaces" | "into" | "resources">

/** What a finished project restore leaves to the person. A copy leaves the domains on the original,
 * `copyOf`. A project back under its own name can `attach` its domains from the backup. Nothing
 * follows a restore of only domains. */
export function afterRestore(
  restore: Restore,
):
  | { copyOf: string }
  | { attach: Extract<Schemas.BackupsPlanRequest, { op: "attachDomains" }> }
  | undefined {
  const source = restore.namespaces[0]
  if (!source || (restore.resources?.length ?? 0) > 0) return undefined
  if (restore.into) return { copyOf: source }
  return { attach: { op: "attachDomains", backup: restore.backup, namespace: source } }
}

/** The projects a backup can restore: those it names, or, when it names none, every project
 * Zeabur manages and the deleted projects it holds. */
export function restoreChoices(
  named: readonly string[],
  projects: readonly Project[],
  deleted: readonly string[] = [],
): string[] {
  if (named.length > 0) return [...named].sort()
  const current = projects.filter((p) => p.adopted && !p.system).map((p) => p.name)
  return [...new Set([...current, ...deleted])].sort()
}

/** What the backup's restore button does: make a copy when every project it names exists,
 * restore under the original name when every one is gone, else let the person choose. */
export function restoreEntry(
  named: readonly string[],
  projects: readonly Project[],
): "copy" | "sameName" | "choose" {
  const exists = named.map((name) => projects.some((p) => p.name === name))
  if (exists.length === 0) return "choose"
  if (exists.every(Boolean)) return "copy"
  return exists.some(Boolean) ? "choose" : "sameName"
}

/** Why the restore cannot be planned yet: no project chosen, or a new name that is taken. A
 * project that is gone restores under its own name, so it needs no new one. */
export function restoreProblem(
  namespace: string,
  into: string,
  projects: readonly Project[],
): "restoreNone" | "intoTaken" | undefined {
  if (!namespace) return "restoreNone"
  const taken = (name: string) => projects.some((p) => p.name === name)
  if (!taken(namespace)) return undefined
  return !into || into === namespace || taken(into) ? "intoTaken" : undefined
}
