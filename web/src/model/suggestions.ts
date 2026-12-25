// A project's suggestions as its page lists them: one row for each rule, with every service it
// found, and what the row's button does. The server decides the group, the fix and its values.
import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { parseQuantity } from "@/lib/amount"
import { fixOf, fixPlan, type FixForm } from "@/model/fixes"
import { serviceTitle } from "@/model/service"

type Gap = Schemas.Gap
type Listed = Schemas.ListedGap
type Project = Schemas.Project
type PlanAsk = NonNullable<ReturnType<typeof fixPlan>>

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
    group: found[0]?.group ?? "outage",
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
  if (gap.fix.type === "createPolicies" && services) return services.split(",")
  const service = project?.services.find((s) => s.id === gap.service)
  return [service ? serviceTitle(service) : (claim ?? gap.subject.name)]
}

export const isBroken = (gap: Listed) => gap.group === "broken"

/** The groups of the page, in its order. A problem is under Needs attention. */
export const groups = ["dataLoss", "outage", "security"] as const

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

/** Whether the container has no memory limit. One that has it keeps it as it is written. */
export const lacksMemoryLimit = (gap: Gap) =>
  gap.message.params?.missing?.split(",").includes("limits.memory") ?? false

/** Whether the only thing missing is what the container reserves. */
export const onlyRequests = (row: SuggestionRow) =>
  row.rule === "resource-limits" && !row.gaps.some(lacksMemoryLimit)

/** A finding that the row's drawer can change with one value. */
export interface Setting {
  key: string
  gap: Listed
  /** The container, when its service has several. */
  container?: string
  /** The memory request that the container has already. */
  reserved?: string
}

type SetType = "setResources" | "addReadinessCheck"

/** What the button of a row does. */
export type Step =
  /** Sets every service at once in a drawer; `rest` has a value to choose or another way. */
  | { as: "set"; type: SetType; settings: Setting[]; rest: Listed[] }
  | { as: "plan"; type: Gap["fix"]["type"]; ask: PlanAsk }
  | { as: "open"; form: FixForm }
  | { as: "backups" }
  | { as: "install"; component: string }
  /** Only a cluster administrator can act. */
  | { as: "none" }
  /** A person decides: what was found, with the ways to change it. */
  | { as: "look" }

const settable = (gap: Listed, project: Project, t: Translate) =>
  (gap.fix.type === "setResources" || gap.fix.type === "addReadinessCheck") &&
  fixPlan(gap, project, t) !== undefined
const backupTypes: readonly string[] = [
  "backUpDatabase",
  "backUpVolume",
  "backUpCluster",
] satisfies Gap["fix"]["type"][]

export function stepOf(row: SuggestionRow, project: Project | undefined, t: Translate): Step {
  const { gaps } = row
  const [first] = gaps
  if (!first || !project) return { as: "look" }
  const every = (types: readonly string[]) => gaps.every((gap) => types.includes(gap.fix.type))
  if (every(["enforceNetworkPolicies"])) return { as: "none" }
  const component = componentOf(first)
  if (component && gaps.every((gap) => componentOf(gap) === component))
    return { as: "install", component }
  if (gaps.length > 1 && every(backupTypes)) return { as: "backups" }
  const set = gaps.filter((gap) => settable(gap, project, t))
  if (set.length > 0)
    return {
      as: "set",
      type: row.rule === "resource-limits" ? "setResources" : "addReadinessCheck",
      settings: set.map((gap) => settingOf(gap, project)),
      rest: gaps.filter((gap) => !set.includes(gap)),
    }
  if (gaps.length > 1 || first.fix.type === "createDatabase" || cutsPublicPorts(first))
    return { as: "look" }
  const { ask, form } = fixOf(first, project, t)
  if (ask) return { as: "plan", type: first.fix.type, ask }
  return form ? { as: "open", form } : { as: "look" }
}

const componentOf = ({ fix }: Gap) => (fix.type === "installComponent" ? fix.component : undefined)

/** The policies of the fix also stop public ports, which only the finding's own sentence says. */
const cutsPublicPorts = (gap: Gap) =>
  gap.fix.type === "createPolicies" &&
  (gap.message.params?.cuts?.split(",").includes("published") ?? false)

function settingOf(gap: Listed, project?: Project): Setting {
  const container = containerOf(gap)
  const containers = project?.services.find((s) => s.id === gap.service)?.containers
  const requests = containers?.find((c) => c.name === container)?.resources?.requests
  return {
    key: `${gap.about}/${container}`,
    gap,
    container: (containers?.filter((c) => !c.init).length ?? 0) > 1 ? container : undefined,
    reserved: requests?.memory,
  }
}

const containerOf = ({ fix }: Gap): string | undefined =>
  "values" in fix ? fix.values?.container : undefined

const MIB = 2 ** 20

/** The memory limit a fix suggests, in whole MiB. */
export function suggestedMib({ fix }: Gap): string {
  if (fix.type !== "setResources") return ""
  return String(Math.ceil((parseQuantity(fix.values.limits.memory ?? "") ?? 0) / MIB))
}

export const isMib = (typed: string) => /^\d+$/.test(typed) && Number(typed) > 0

/** The gap with `mib` as its memory limit. What the container reserves is never more than that. */
function withMemory({ gap, reserved }: Setting, mib: string): Listed {
  if (gap.fix.type !== "setResources") return gap
  const { values } = gap.fix
  const limit = `${mib}Mi`
  const request = parseQuantity(values.requests.memory ?? reserved ?? "") ?? 0
  const requests =
    request > Number(mib) * MIB ? { ...values.requests, memory: limit } : values.requests
  return {
    ...gap,
    fix: {
      ...gap.fix,
      values: { ...values, requests, limits: { ...values.limits, memory: limit } },
    },
  }
}

/** One plan for the chosen settings, with the memory typed for each. */
export function setAsk(
  chosen: { setting: Setting; mib?: string }[],
  title: string,
  project: Project,
  t: Translate,
): PlanAsk {
  return {
    title,
    via: "suggestion",
    changes: chosen.flatMap(
      ({ setting, mib }) =>
        fixPlan(mib === undefined ? setting.gap : withMemory(setting, mib), project, t)?.changes ??
        [],
    ),
  }
}

/** The change that skips a row's suggestions for everyone in the project, or brings them back. */
export const skipChange = (row: SuggestionRow, skipped: boolean): Schemas.Change => ({
  op: "skipSuggestion",
  rule: row.rule,
  about: [...new Set(row.gaps.map((gap) => gap.about))],
  skipped,
})
