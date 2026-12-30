// A project's suggestions as its page lists them: one row for each rule, with every service it
// found, and what the row's button does. The server decides the group and the fix.
import type { Schemas } from "@/api/client"
import { fixForm, type FixForm } from "@/model/fixes"
import { serviceTitle } from "@/model/service"

type Gap = Schemas.Gap
type Listed = Schemas.ListedGap
type Project = Schemas.Project

export interface SuggestionRow {
  rule: Schemas.GapRule
  group: Schemas.GapGroup
  gaps: Listed[]
  /** What it is about, each once: services as the page names them, else objects. */
  names: string[]
  /** What the names are. */
  noun: "service" | "project" | "object"
}

/** One row for each rule, in the server's order. */
export function rowsOf(gaps: Listed[], project?: Project): SuggestionRow[] {
  const byRule = new Map<Schemas.GapRule, Listed[]>()
  for (const gap of gaps) byRule.set(gap.rule, [...(byRule.get(gap.rule) ?? []), gap])
  return [...byRule].map(([rule, found]) => ({
    rule,
    group: found[0]?.group ?? "broken",
    gaps: found,
    names: [...new Set(found.flatMap((gap) => namesOf(gap, project)))],
    noun: nounOf(found),
  }))
}

function nounOf(gaps: Listed[]): SuggestionRow["noun"] {
  if (gaps.every((gap) => gap.service ?? gap.message.params?.services)) return "service"
  return gaps.every((gap) => gap.subject.kind === "Namespace") ? "project" : "object"
}

function namesOf(gap: Listed, project?: Project): string[] {
  const { from, to, claim, services } = gap.message.params ?? {}
  if (gap.fix.type === "allowConnection") return [`${from} → ${to}`]
  // One finding for the whole project, with the services in its sentence.
  if (gap.fix.type === "limitConnections" && services) return services.split(",")
  const service = project?.services.find((s) => s.id === gap.service)
  return [service ? serviceTitle(service) : (claim ?? gap.subject.name)]
}

export const isBroken = (gap: Listed) => gap.group === "broken"

/** Data that the next replacement of a replica loses comes before data that a failure can lose. */
function place({ rule, group }: SuggestionRow): number {
  if (rule === "ephemeral-data") return 0
  return group === "dataLoss" ? 1 : 2
}

/** The suggestions among `gaps`, those about lost data first. A problem is under Needs attention. */
export function suggestionsOf(gaps: Listed[], project?: Project): SuggestionRow[] {
  const rows = rowsOf(
    gaps.filter((gap) => !isBroken(gap)),
    project,
  )
  return rows.toSorted((a, b) => place(a) - place(b))
}

/** What is left to do, without what a person skipped. */
export const open = (gaps: Listed[]) => gaps.filter((gap) => !gap.skipped)

/** The suggestions about one object, `Kind/name`. */
export const aboutOne = (gaps: Listed[], about: string) => gaps.filter((gap) => gap.about === about)

/** The warnings the map marks on one of its nodes. They lead to the page of suggestions; what is
 * broken is under Needs attention, above the map. */
export const warningsAbout = (gaps: Listed[], object: { kind: string; name: string }) =>
  open(aboutOne(gaps, `${object.kind}/${object.name}`)).filter(
    (gap) => gap.severity === "warning" && !isBroken(gap),
  )

/** What the button of a row does. */
export type Step =
  | { as: "open"; form: FixForm }
  | { as: "backups" }
  | { as: "install"; component: string }
  /** The check of the services' permissions, which has no form: it is only on or off. */
  | { as: "warn" }
  /** The deletion that waits for a component that is gone. */
  | { as: "finish"; build: string }
  /** Only a cluster administrator can act. */
  | { as: "none" }
  /** A person decides: what was found, with the ways to change it. */
  | { as: "look" }

const backupTypes: readonly string[] = [
  "backUpDatabase",
  "backUpVolume",
  "backUpCluster",
] satisfies Gap["fix"]["type"][]

export function stepOf({ gaps }: SuggestionRow, project: string): Step {
  const [first] = gaps
  if (!first) return { as: "look" }
  const component = componentOf(first)
  if (component && gaps.every((gap) => componentOf(gap) === component))
    return { as: "install", component }
  if (gaps.length > 1)
    return { as: gaps.every((gap) => backupTypes.includes(gap.fix.type)) ? "backups" : "look" }
  if (first.fix.type === "enforceNetworkPolicies") return { as: "none" }
  if (first.fix.type === "finishBuildDeletion") return { as: "finish", build: first.fix.build }
  if (first.fix.type === "warnRestricted") return { as: "warn" }
  const form = fixForm(first, project)
  return form ? { as: "open", form } : { as: "look" }
}

const componentOf = ({ fix }: Gap) => (fix.type === "installComponent" ? fix.component : undefined)

/** The change that skips a row's suggestions for everyone in the project, or brings them back. */
export const skipChange = (row: SuggestionRow, skipped: boolean): Schemas.Change => ({
  op: "skipSuggestion",
  rule: row.rule,
  about: [...new Set(row.gaps.map((gap) => gap.about))],
  skipped,
})
