import type { Schemas } from "@/api/client"
import type { Locale, Translate } from "@/i18n"
import {
  bounded,
  countRows,
  editGroups,
  FEW,
  isBulk,
  outcomeGroups,
  type EditGroup,
  type MountsOf,
  type OutcomeGroup,
} from "@/components/plan/groups"
import { actionOfChange, rolling, sentenceOf } from "@/components/plan/ops"
import { kindName } from "@/i18n/kind-name"
import { editCount, partOf } from "@/model/draft"
import { problemText } from "@/model/problem"
import { replicasBefore, undoOf, type PodsOf } from "@/model/undo"

type Change = Schemas.Change
type WorkloadRef = Schemas.WorkloadRef
type Reason = Schemas.RiskReason
type Plan = Pick<Schemas.PlanResponse, "objects" | "impact" | "warnings"> & {
  preview?: Schemas.Preview
  risk?: Schemas.Risk
}

const workloadKinds = new Set(["Deployment", "StatefulSet", "DaemonSet", "Job", "CronJob"])

/** A workload the plan creates starts its replicas; it replaces none. */
const created = (o: Plan["objects"][number]) =>
  o.write.type === "create" || (o.write.type === "apply" && o.before == null)

export function replaced(plan: Plan): WorkloadRef[] {
  return plan.objects
    .filter(
      (o) =>
        workloadKinds.has(o.target.kind) &&
        !created(o) &&
        o.changes.some((c) => c.path === "spec.template" || c.path.startsWith("spec.template.")),
    )
    .map((o) => ({
      kind: o.target.kind as WorkloadRef["kind"],
      name: o.target.name,
    }))
}

const same = (a: WorkloadRef, b: WorkloadRef) => a.kind === b.kind && a.name === b.name

/** What a container starts now; nothing for its image's own command. */
export type StartOf = (
  workload: WorkloadRef,
  container?: string | null,
) => Schemas.StartCommand | undefined

/** Whether the workload's strategy stops the old replicas before new ones start. */
function stopsFirst(plan: Plan, workload: WorkloadRef): boolean {
  const strategy = plan.preview?.rollouts.find((r) => same(r.workload, workload))?.strategy
  return strategy === "Recreate" || strategy === "OnDelete"
}

/** `undefined` where the sentence of what happens already says it. */
const consequences: Record<Reason, ((t: Translate, ask: Asked) => string | undefined) | undefined> =
  {
    interrupts: undefined,
    scaleToZero: undefined,
    deletesKeys: undefined,
    rollback: undefined,
    storage: undefined,
    yamlEdit: undefined,
    removesDomain: undefined,
    isolates: (t, ask) =>
      ask.changes.some((c) => c.op === "egressLimit")
        ? undefined
        : t("confirm.isolates", ask.service?.name),
    isolatesProject: (t) => t("confirm.isolatesProject"),
    opensPort: (t) => t("risk.opensPort"),
    deletes: undefined,
  }

/** The consequences the plan's risk reasons have beyond its lines, as one text. */
function consequenceOf(
  t: Translate,
  risk: Schemas.Risk | undefined,
  ask: Asked,
): string | undefined {
  const said = (risk?.reasons ?? []).flatMap((c) => consequences[c.reason]?.(t, ask) ?? [])
  return said.length > 0 ? t("common.sentences", said) : undefined
}

interface Fact {
  text: string
  tone?: "ok" | "warn"
}

export interface CommandChange {
  before?: Schemas.StartCommand
  after?: Schemas.StartCommand
}

export interface Description {
  consequence?: string
  /** For several changes of high risk: what they put at risk, together. */
  risk?: string
  lines: string[]
  /** The full names behind a line's "and N more", by line. */
  more: Record<string, string[]>
  /** The commands before and after a line's change, by line. */
  commands: Record<string, CommandChange>
  action: string
  /** The workloads whose replicas the lines or the facts already speak of. */
  said: WorkloadRef[]
  /** What it costs beyond the lines: whether data stays, whether it can be undone. */
  cost?: string
  /** For many changes: the conclusion, kept in view above the groups. */
  facts?: Fact[]
  edits?: EditGroup[]
  outcomes?: OutcomeGroup[]
  /** The lines do not say which fields go, so the review lists them. */
  listsRemovals: boolean
}

export interface SummaryRow {
  title: string
  hint?: string
}

export interface Summary {
  lines: string[]
  action: string
  /** What happens, in rows that take the place of the plan's own list. */
  rows?: SummaryRow[] | ((preview: Schemas.Preview) => SummaryRow[])
}

/** What a plan of what is left does, object by object: its changes also name what is done. */
export function sayLeft(t: Translate, left: readonly Schemas.PlannedObject[]): Summary {
  if (left.length === 0) return { lines: [t("effects.nothingLeft")], action: t("effects.finish") }
  const named = (type: "create" | "delete" | "change") =>
    left
      .filter(
        ({ write }) =>
          (write.type === "create" || write.type === "delete" ? write.type : "change") === type,
      )
      .map(({ target }) => `${kindName(t, target.kind)} ${target.name}`)
  const lines = (["create", "change", "delete"] as const).flatMap((type) => {
    const names = named(type)
    return names.length > 0 ? [t(`effects.left.${type}`, t("common.list", names))] : []
  })
  return { lines, action: t("effects.apply") }
}

export interface Asked {
  changes: readonly Change[]
  service?: WorkloadRef
  /** A form's own words for what it asks when its changes are only the means: the review's
   * lines, in place of the changes' own, and its button. */
  summary?: Summary
}

const saysItsYaml = (ask: Asked) => !ask.summary && writtenCreates(ask.changes)

export function describe(
  t: Translate,
  ask: Asked,
  plan: Plan,
  podsOf: PodsOf,
  mountsOf: MountsOf = () => [],
  startOf: StartOf = () => undefined,
): Description {
  if (saysItsYaml(ask)) return describeWritten(t, ask, plan)
  const more: Record<string, string[]> = {}
  const named: Named = (names, sentence) => {
    const { text, rest } = bounded(t, names)
    const line = sentence(text)
    if (rest.length > 0) more[line] = names
    return line
  }
  const groups = groupsOf(t, ask, plan, podsOf, mountsOf)
  const { edits, outcomes } = groups
  const spoken = [...spokenByChanges(ask, plan, !!edits), ...warnedOf(plan)]
  const rolled = rolledUnsaid(plan, spoken)
  const reach = reached(t, ask, plan, named)
  const lines = [
    ...sentencesOf(t, ask, plan, !!outcomes, !!edits),
    ...terminalLines(t, plan),
    ...rollbackLines(t, ask, plan),
    ...rolled.map((workload) => rolling(t, workload, plan)),
    ...reach.lines,
  ]
  const risk = riskOf(t, plan.risk, ask, named)
  return {
    consequence: consequenceOf(t, plan.risk, ask),
    risk,
    lines: [...new Set(lines)].filter((line) => !risk?.includes(line)),
    more,
    commands: commandsOf(t, ask, plan, startOf),
    action: actionOf(t, ask, plan.risk),
    said: [...spoken, ...rolled, ...scaled(ask, plan), ...reach.workloads],
    cost: costOf(t, ask, plan, mountsOf),
    facts: factsOf(t, groups, ask, plan),
    edits,
    outcomes,
    listsRemovals: !edits && ask.changes.some((c) => replacesWhole.has(c.op)),
  }
}

type Groups = Pick<Description, "edits" | "outcomes">

/** Many changes are read in groups: a bulk action's by outcome, any other's by field. */
function groupsOf(
  t: Translate,
  ask: Asked,
  plan: Plan,
  podsOf: PodsOf,
  mountsOf: MountsOf,
): Groups {
  if (editCount(ask.changes) <= FEW) return {}
  if (isBulk(ask.changes))
    return { outcomes: outcomeGroups(t, ask.changes, plan, podsOf, mountsOf) }
  const fields = editGroups(t, plan)
  return fields.length > 0 ? { edits: fields } : {}
}

/** The workloads whose replicas a change's own sentence or its group speaks of. */
function spokenByChanges(ask: Asked, plan: Plan, grouped: boolean): WorkloadRef[] {
  const spoken = ask.changes.flatMap((c) =>
    c.op === "restart" || c.op === "swapClaim" ? [c.workload] : [],
  )
  if (grouped && ask.service && !stopsFirst(plan, ask.service)) spoken.push(ask.service)
  return spoken
}

/** The workloads that a warning says can stay down. */
const warnedOf = (plan: Plan): WorkloadRef[] =>
  plan.warnings.flatMap((w) => (w.type === "commandUnproven" ? [w.workload] : []))

function commandsOf(
  t: Translate,
  ask: Asked,
  plan: Plan,
  startOf: StartOf,
): Record<string, CommandChange> {
  const commands = ask.changes.flatMap((change): [string, CommandChange][] => {
    const line = () => sentenceOf(t, change, plan)
    if (change.op === "startCommand") {
      const before = startOf(change.workload, change.container)
      return [[line(), { before, after: change.set ?? undefined }]]
    }
    if (change.op !== "editTask" || !change.command) return []
    const before = startOf({ kind: "CronJob", name: change.cronJob })
    return [[line(), { before, after: change.command }]]
  })
  return Object.fromEntries(commands)
}

/** The workloads that roll and are not spoken of yet. Where all replicas stop first, the preview
 * says so, highlighted. */
function rolledUnsaid(plan: Plan, spoken: readonly WorkloadRef[]): WorkloadRef[] {
  const rolled: WorkloadRef[] = []
  for (const workload of replaced(plan))
    if (![...spoken, ...rolled].some((w) => same(w, workload)) && !stopsFirst(plan, workload))
      rolled.push(workload)
  return rolled
}

function rollbackLines(t: Translate, ask: Asked, plan: Plan): string[] {
  const rollsBack = ask.changes.some((c) => c.op === "rollback")
  return rollsBack && hasWarning(plan, "configNotRolledBack") ? [t("confirm.notRolledBack")] : []
}

/** What the plan does to workloads that no change names: the sentences, and the workloads whose
 * replicas they speak of. */
function reached(
  t: Translate,
  ask: Asked,
  plan: Plan,
  named: Named,
): { lines: string[]; workloads: WorkloadRef[] } {
  const data = ask.changes.find((c) => c.op === "data")
  const dataName = data?.op === "data" ? data.name : undefined
  const lines: string[] = []
  const waiting = plan.warnings.flatMap((w) => (w.type === "restartNeeded" ? w.workloads : []))
  if (waiting.length > 0)
    lines.push(
      named(
        waiting.map((w) => w.name),
        (names) =>
          dataName
            ? t("confirm.readersKeepOld", names, dataName, waiting.length)
            : t("confirm.keepsOld", names, waiting.length),
      ),
    )
  const reloader = plan.warnings.find((w) => w.type === "reloaderRestarts")
  const reloaded = reloader?.workloads ?? []
  if (reloader) lines.push(reloaderSentence(t, reloader, named))
  const others = alsoAffected(ask, plan, [...waiting, ...reloaded])
  if (others.length > 0)
    lines.push(
      named(
        others.map((w) => w.name),
        (names) =>
          dataName
            ? t("confirm.alsoReads", names, dataName, others.length)
            : t("confirm.alsoAffects", names),
      ),
    )
  return { lines, workloads: [...waiting, ...reloaded] }
}

function reloaderSentence(
  t: Translate,
  { workloads, confirmed }: Extract<Schemas.PlanWarning, { type: "reloaderRestarts" }>,
  named: Named,
): string {
  const key = confirmed ? "confirm.reloaderRestarts" : "confirm.reloaderMayRestart"
  return named(
    workloads.map((w) => w.name),
    (names) => t(key, names, workloads.length),
  )
}

/** The scaled workloads whose own sentence says it all: a strategy that stops first is said too. */
const scaled = (ask: Asked, plan: Plan): WorkloadRef[] =>
  ask.changes
    .flatMap((c) => (c.op === "scale" ? [c.workload] : []))
    .filter((workload) => !stopsFirst(plan, workload))

const acting = new Set<Change["op"]>(["restart", "scale", "configReload"])

/** The workloads the plan reaches that no other sentence speaks of. */
function alsoAffected(ask: Asked, plan: Plan, spokenOf: readonly WorkloadRef[]): WorkloadRef[] {
  if (ask.changes.some((c) => acting.has(c.op))) return []
  const names = ask.changes.flatMap((c) => (c.op === "delete" ? [c.name] : namedBy(c)))
  const known = [...replaced(plan), ...spokenOf, ...(ask.service ? [ask.service] : [])]
  // An edit names no workload, but its object can be one.
  const written = plan.objects.filter((o) => o.change != null).map((o) => o.target)
  const isKnown = (w: WorkloadRef) =>
    known.some((k) => same(k, w)) || written.some((o) => o.kind === w.kind && o.name === w.name)
  return plan.impact.filter((w) => !names.includes(w.name) && !isKnown(w))
}

/** Changes that write a whole object or version, so a field can go without being named. */
const replacesWhole = new Set<Change["op"]>(["edit", "rollback", "upgradeTemplate"])

/** The workloads a change names: its sentence speaks of them. */
function namedBy(change: Change): string[] {
  return [
    "workload" in change ? change.workload?.name : undefined,
    "cronJob" in change ? change.cronJob : undefined,
    "from" in change && typeof change.from === "object" ? change.from?.name : undefined,
  ].filter((name) => name !== undefined)
}

const grouped = new Set<string | undefined>(["variables", "compute", "health-checks"])

/** A sentence for each change, less what the form's summary or the groups say instead. */
function sentencesOf(
  t: Translate,
  ask: Asked,
  plan: Plan,
  outcomes: boolean,
  edits: boolean,
): string[] {
  if (ask.summary) return [...ask.summary.lines]
  if (outcomes) return []
  // Grouped, the rows say what variables, compute and health checks change.
  return ask.changes
    .filter((change) => !(edits && grouped.has(partOf(change))))
    .map((change) => sentenceOf(t, change, plan))
    .filter(Boolean)
}

/** Whether the changes create objects a person wrote as YAML. */
function writtenCreates(changes: readonly Change[]): boolean {
  return changes.length > 0 && changes.every((c) => c.op === "create" && !!c.yaml)
}

/** Objects written as YAML, in the order the plan creates them. */
function describeWritten(t: Translate, ask: Asked, plan: Plan): Description {
  const objects = plan.objects.map((o) => `${kindName(t, o.target.kind)} ${o.target.name}`)
  const [one] = plan.objects
  const lines =
    one && plan.objects.length === 1
      ? [t("confirm.create", kindName(t, one.target.kind), one.target.name)]
      : [t("create.createsMany", objects.length, t("common.list", objects))]
  return {
    lines,
    more: {},
    commands: {},
    action: actionOf(t, ask),
    said: [],
    cost: plan.objects.length > 1 ? t("create.noTransaction") : undefined,
    listsRemovals: false,
  }
}

/** The service an isolating change shuts off, when the review knows it. */
const isolated = (ask: Asked) =>
  ask.changes.find((c) => c.op === "egressLimit")?.workload.name ?? ask.service?.name

type Named = (names: string[], sentence: (list: string) => string) => string

const risks: Record<
  Exclude<Reason, "interrupts" | "scaleToZero">,
  (t: Translate, ask: Asked) => string | undefined
> = {
  deletesKeys: (t) => t("risk.deletesKeys"),
  rollback: (t) => t("risk.rollback"),
  storage: (t, ask) =>
    ask.changes.some((c) => c.op !== "removeVolume" && c.op !== "delete")
      ? t("risk.storage")
      : undefined,
  yamlEdit: (t) => t("confirm.yamlAsIs"),
  removesDomain: (t) => t("risk.removesDomain"),
  isolates: (t, ask) => t("confirm.isolates", isolated(ask)),
  isolatesProject: (t) => t("confirm.isolatesProject"),
  opensPort: (t) => t("risk.opensPort"),
  deletes: (t) => t("risk.deletes"),
}

/** What several high-risk changes put at risk, one sentence per reason. */
function riskOf(
  t: Translate,
  risk: Schemas.Risk | undefined,
  ask: Asked,
  named: Named,
): string | undefined {
  if (ask.changes.length < 2) return undefined
  const sentences = (risk?.reasons ?? []).flatMap(({ reason, workloads = [] }) => {
    const names = workloads.map((w) => w.name)
    switch (reason) {
      case "interrupts":
        return named(names, (list) => t("risk.interrupts", list, names.length))
      case "scaleToZero":
        return named(names, (list) => t("risk.scaleToZero", list, names.length))
      default:
        return risks[reason](t, ask) ?? []
    }
  })
  return sentences.length > 0 ? t("common.sentences", sentences) : undefined
}

/** Whether data stays and whether it can be undone, where that is not obvious. */
function costOf(t: Translate, ask: Asked, plan: Plan, mountsOf: MountsOf): string | undefined {
  const parts: string[] = []
  const touched = ask.changes.flatMap((c) =>
    c.op === "restart" || c.op === "scale" ? [c.workload] : [],
  )
  const keeping = touched.filter((w) => mountsOf(w).length > 0)
  const [one] = keeping
  if (one && (plan.preview?.dataLoss.length ?? 0) === 0)
    parts.push(
      touched.length === 1
        ? t("plan.cost.dataStaysOne", one.name, t("common.list", mountsOf(one)))
        : t("plan.cost.dataStays", keeping.length),
    )
  if (undoOf(ask.changes, plan)) parts.push(t("plan.cost.undo"))
  return parts.length > 0 ? t("common.sentences", parts) : undefined
}

function outcomeFacts(t: Translate, groups: readonly OutcomeGroup[]): Fact[] {
  return groups.map((g): Fact => ({
    text: t(`plan.outcome.${g.outcome}.count`, g.rows.length),
    tone: g.outcome === "stops" || g.outcome === "down" ? "warn" : undefined,
  }))
}

function rolloutFact(t: Translate, rollout: Schemas.Rollout): Fact {
  if (rollout.downtime) return { text: t("plan.fact.downBriefly"), tone: "warn" }
  if (rollout.replicas === 0) return { text: t("plan.fact.stops"), tone: "warn" }
  return {
    text: t(rollout.actions.includes("roll") ? "plan.fact.rolls" : "plan.fact.staysUp"),
  }
}

/** The conclusion of many changes; a few are read line by line. */
function factsOf(
  t: Translate,
  { edits, outcomes }: Groups,
  ask: Asked,
  plan: Plan,
): Fact[] | undefined {
  if (outcomes) return outcomeFacts(t, outcomes)
  return edits ? editFacts(t, edits, ask, plan) : undefined
}

function editFacts(t: Translate, groups: readonly EditGroup[], ask: Asked, plan: Plan): Fact[] {
  return [
    ...countFacts(t, groups),
    ...replicaFacts(t, ask, plan),
    ...serviceRolloutFacts(t, ask, plan),
  ]
}

function countFacts(t: Translate, groups: readonly EditGroup[]): Fact[] {
  const { removed, changed, added } = countRows(groups)
  const facts: Fact[] = []
  if (removed > 0) facts.push({ text: t("plan.fact.removed", removed), tone: "warn" })
  if (changed > 0) facts.push({ text: t("plan.fact.changed", changed) })
  if (added > 0) facts.push({ text: t("plan.fact.added", added) })
  return facts
}

function replicaFacts(t: Translate, ask: Asked, plan: Plan): Fact[] {
  const scale = ask.changes.find((c) => c.op === "scale")
  if (scale?.op !== "scale") return []
  const from = replicasBefore(plan, scale.workload)
  if (from === undefined || from === scale.replicas) return []
  return [{ text: t("plan.fact.replicas", from, scale.replicas) }]
}

function serviceRolloutFacts(t: Translate, ask: Asked, plan: Plan): Fact[] {
  const rollout = plan.preview?.rollouts.find((r) => ask.service && same(r.workload, ask.service))
  return rollout?.actions.some((a) => a === "roll" || a === "scale")
    ? [rolloutFact(t, rollout)]
    : []
}

const minutes = (seconds: number) => Math.max(1, Math.ceil(seconds / 60))

/** What a debug container or tools pod plan means for the person, in sentences. */
export function terminalLines(t: Translate, plan: Pick<Plan, "warnings">): string[] {
  return plan.warnings.flatMap((w) => {
    switch (w.type) {
      case "debugContainerStays":
        return [t("confirm.debugStays")]
      case "debugContainerReused":
        return [t("confirm.debugReused")]
      case "toolsPodReused":
        return [t("confirm.toolsReused")]
      case "toolsPod": {
        const expires = w.credentialExpiresAt ? Date.parse(w.credentialExpiresAt) : NaN
        return [
          t("confirm.toolsActsAs", w.person),
          Number.isNaN(expires)
            ? undefined
            : t("confirm.toolsCredential", minutes((expires - Date.now()) / 1000)),
          t("confirm.toolsStops", minutes(w.deadlineSeconds), minutes(w.graceSeconds)),
        ].filter((line): line is string => !!line)
      }
      default:
        return []
    }
  })
}

function hasWarning(plan: Plan, code: Schemas.PlanWarning["type"]): boolean {
  return plan.warnings.some((w) => w.type === code)
}

/** The undo toast's title: the one change's sentence, or what the many do, counted. */
export function undoTitle(t: Translate, undo: readonly Change[], asked: readonly Change[]): string {
  const [one] = undo
  if (one && undo.length === 1) return sentenceOf(t, one)
  if (undo.every((c) => c.op === "scale"))
    return asked.every((c) => c.op === "scale" && c.replicas === 0)
      ? t("undo.scaleUp", undo.length)
      : t("undo.scaleBack", undo.length)
  return t("undo.many", undo.length)
}

const storageOps = new Set<Change["op"]>([
  "addVolume",
  "expandVolume",
  "editMount",
  "removeVolume",
  "swapClaim",
])

// Copied S3 keys, a new service and a new store open into creates: a form that sends one still
// creates.
const opOf = (change: Change): Change["op"] =>
  change.op === "copyS3Keys" ||
  change.op === "createBuiltService" ||
  change.op === "createImageService" ||
  change.op === "createObjectStorage"
    ? "create"
    : change.op

/** The button's words; `risk` is the plan's, which tells an isolating policy from one that
 * lets traffic in. */
export function actionOf(t: Translate, ask: Asked, risk?: Schemas.Risk): string {
  const [change] = ask.changes
  if (!change) return t("plan.apply")
  if (ask.summary) return ask.summary.action
  const many = manyAction(t, ask.changes)
  if (many) return many
  return actionOfChange(t, change, ask.changes, risk)
}

/** The button for changes of more than one kind, or for only creates or only storage. */
function manyAction(t: Translate, changes: readonly Change[]): string | undefined {
  const ops = new Set(changes.map(opOf))
  const count = changes.length
  if (count > 1 && ops.size === 1 && ops.has("create")) return t("create.buttonMany", count)
  if (count > 1 && [...ops].every((op) => storageOps.has(op))) return t("action.saveVolumes")
  if (ops.size > 1) return t("action.applyMany", editCount(changes))
  return undefined
}

export interface Failure {
  title: string
  description?: string
  review: boolean
}

/** Reads only the problem's typed members and keyed sentences, never its English wording. */
export function failureOf(t: Translate, locale: Locale, problem: Schemas.Problem): Failure {
  // Refused because Helm, Argo CD or Flux would undo it (a 409): reviewing again cannot help.
  const tool = problem.managedBy
  if (tool)
    return {
      title: t("toast.managed", tool),
      description: tool === "Helm" ? t("toast.managedHelm") : t("toast.managedGit", tool),
      review: false,
    }
  const text = problemText(t, locale, problem)
  return {
    title: text.headline,
    description: t("common.sentences", [text.why, text.fix]),
    review: problem.kind === "changed",
  }
}

/** What becomes of a deleted claim's data. Its PersistentVolume and StorageClass are cluster-wide,
 * so a developer often cannot read the reclaim policy: then it says what usually happens, deleted
 * (the default of a dynamically provisioned volume), and when an admin can still recover it. */
export function claimDataSaid(
  t: Translate,
  warning: Extract<Schemas.PlanWarning, { type: "claimDataMayBeLost" }>,
): { text: string; kept: boolean } {
  switch (warning.reclaimPolicy) {
    case "Retain":
      return {
        text: t("warn.claimDataRetained", warning.claim, warning.volume ?? ""),
        kept: true,
      }
    case "Delete":
      return {
        text: t("warn.claimDataDeleted", warning.claim, warning.volume ?? ""),
        kept: false,
      }
    default:
      return {
        text: t("warn.claimDataUnlessRetained", warning.claim),
        kept: false,
      }
  }
}
