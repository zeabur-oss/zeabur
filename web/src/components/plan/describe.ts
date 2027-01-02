import { losesDisks, replaceEffects } from "@/model/replace-effects"
import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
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
import { toolNotes } from "@/model/managed"
import { replicasBefore, type PodsOf } from "@/model/undo"

type Change = Schemas.Change
type WorkloadRef = Schemas.WorkloadRef
type Reason = Schemas.AskReason
/** Why the plan asks, as its button and its sentences read it. */
type Reasons = Pick<Schemas.Decision, "reasons" | "deletion">
type Plan = Pick<Schemas.PlanResponse, "objects" | "impact" | "warnings"> & {
  preview?: Schemas.Preview
  decision?: Reasons
}

const same = (a: WorkloadRef, b: WorkloadRef) => a.kind === b.kind && a.name === b.name

const workloadKinds = new Set(["Deployment", "StatefulSet", "DaemonSet", "Job", "CronJob"])

/** A workload the plan creates starts its replicas; it replaces none. */
const created = (o: Schemas.Plan["objects"][number]) =>
  o.write.type === "create" || (o.write.type === "apply" && o.before == null)

/** The workloads whose replicas the plan replaces. */
export function replaced(plan: Pick<Schemas.Plan, "objects">): WorkloadRef[] {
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

interface Fact {
  text: string
  tone?: "ok" | "warn"
}

export interface CommandChange {
  before?: Schemas.StartCommand
  after?: Schemas.StartCommand
}

export interface Description {
  /** Why one change asks, beyond its own line. */
  consequence?: string
  /** Why several changes ask, together. */
  risk?: string
  lines: string[]
  /** The full names behind a line's "and N more", by line. */
  more: Record<string, string[]>
  /** The commands before and after a line's change, by line. */
  commands: Record<string, CommandChange>
  action: string
  /** The workloads whose replicas the lines or the facts already speak of. */
  said: WorkloadRef[]
  /** What it costs beyond the lines: whether data stays. */
  cost?: string
  /** For many changes: the conclusion, kept in view above the groups. */
  facts?: Fact[]
  edits?: EditGroup[]
  outcomes?: OutcomeGroup[]
  /** The lines do not say which fields go, so the review lists them. */
  listsRemovals: boolean
}

export interface SummaryRow {
  warn?: boolean
  title: string
  hint?: string
}

export interface Summary {
  intro?: (plan: Schemas.PlanResponse) => string
  lines: string[]
  action: string
  /** What happens, in rows that take the place of the plan's own list. */
  rows?: SummaryRow[] | ((preview: Schemas.Preview) => SummaryRow[])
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
  const more: Record<string, string[]> = {}
  const named: Named = (names, sentence) => {
    const { text, rest } = bounded(t, names)
    const line = sentence(text)
    if (rest.length > 0) more[line] = names
    return line
  }
  const why = reasonsSaid(t, plan, ask, named)
  const risk = ask.changes.length > 1 ? why : undefined
  const consequence = ask.changes.length > 1 ? undefined : why
  if (saysItsYaml(ask)) return { ...describeWritten(t, ask, plan), consequence, risk, more }
  const groups = groupsOf(t, ask, plan, podsOf, mountsOf)
  const { edits, outcomes } = groups
  const spoken = [...spokenByChanges(ask, plan, !!edits), ...warnedOf(plan)]
  const rolled = rolledUnsaid(plan, spoken)
  const reach = reached(t, ask, plan, named)
  const sentences = sentencesOf(t, ask, plan, !!outcomes, !!edits)
  const lines = [
    ...sentences.filter(Boolean),
    ...terminalLines(t, plan),
    ...rollbackLines(t, ask, plan),
    ...rolled.map((workload) => rolling(t, workload, plan)),
    ...reach.lines,
  ]
  return {
    consequence,
    risk,
    lines: [...new Set(lines)].filter((line) => !risk?.includes(line)),
    more,
    commands: commandsOf(t, ask, plan, startOf),
    action: actionOf(t, ask, plan.decision),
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
  return named(
    workloads.map((w) => w.name),
    (names) =>
      confirmed
        ? t("confirm.reloaderRestarts", names, workloads.length)
        : t("warn.reloaderMayRestart", names),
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
}

/** Whether the changes create objects a person wrote as YAML. */
function writtenCreates(changes: readonly Change[]): boolean {
  return changes.length > 0 && changes.every((c) => c.op === "create" && !!c.yaml)
}

/** Objects written as YAML, in the order the plan creates them. */
function describeWritten(t: Translate, ask: Asked, plan: Plan) {
  const objects = plan.objects.map((o) => `${kindName(t, o.target.kind)} ${o.target.name}`)
  const [one] = plan.objects
  const lines =
    one && plan.objects.length === 1
      ? [t("confirm.create", kindName(t, one.target.kind), one.target.name)]
      : [t("create.createsMany", objects.length, t("common.list", objects))]
  return {
    lines,
    commands: {},
    action:
      one?.after && plan.objects.length === 1
        ? actionOf(t, { changes: [{ op: "create", object: one.after }] }, plan.decision)
        : actionOf(t, ask, plan.decision),
    said: [],
    cost: plan.objects.length > 1 ? t("create.noTransaction") : undefined,
    listsRemovals: false,
  }
}

/** The service an isolating change shuts off, when the review knows it. */
const isolated = (ask: Asked) =>
  ask.changes.find((c) => c.op === "egressLimit")?.workload.name ?? ask.service?.name

type Named = (names: string[], sentence: (list: string) => string) => string

/** The sentence of each reason; none where the data, the template or a warning says it. */
const sentences: Record<
  Exclude<Reason, "interrupts" | "stops">,
  (t: Translate, ask: Asked, plan: Plan) => string | undefined
> = {
  deletes: (t) => t("risk.deletes"),
  // A deletion and a loss of the preview have rows of their own.
  losesData: (t, _, plan) =>
    plan.decision?.deletion || plan.preview?.dataLoss.length ? undefined : t("risk.overwrites"),
  deletesKeys: (t) => t("risk.deletesKeys"),
  changesDatabase: (t) => t("risk.changesDatabase"),
  storage: (t, ask) =>
    ask.changes.some((c) => c.op !== "removeVolume" && c.op !== "delete")
      ? t("risk.storage")
      : undefined,
  removesDomain: (t) => t("risk.removesDomain"),
  closesPort: (t) => t("risk.closesPort"),
  limitsAccess: (t) => t("risk.limitsAccess"),
  isolates: (t, ask) => t("confirm.isolates", isolated(ask)),
  isolatesProject: (t) => t("confirm.isolatesProject"),
  makesPublic: (t) => t("risk.makesPublic"),
  opensPort: (t) => t("risk.opensPort"),
  opensAccess: (t) => t("risk.opensAccess"),
  yamlEdit: (t) => t("confirm.yamlAsIs"),
  upgradesTemplate: () => undefined,
  otherOwner: (t, _, plan) => (toolNotes(plan).length > 0 ? undefined : t("risk.otherOwner")),
  warning: () => undefined,
}

/** The reasons that a change's own sentence says. */
const own: Partial<Record<Reason, readonly Change["op"][]>> = {
  deletes: ["delete", "removeBuild", "deleteProject", "forceDeleteProject"],
  deletesKeys: ["data", "env"],
  storage: ["editMount", "swapClaim", "removeVolume"],
  removesDomain: ["removeDomain", "renameDomain"],
  closesPort: ["publicPort"],
  limitsAccess: ["basicAuth", "ipAllow", "redirect", "maintenance"],
  isolates: ["egressLimit"],
  makesPublic: ["renameDomain"],
  opensAccess: ["basicAuth", "ipAllow"],
  yamlEdit: ["edit"],
}

/** What stops, or is down for a moment. */
function stoppedSaid(
  t: Translate,
  plan: Plan,
  reason: "interrupts" | "stops",
  workloads: readonly WorkloadRef[],
  named: Named,
): string | string[] {
  const names = workloads.map((w) => w.name)
  if (reason === "stops") return named(names, (list) => t("risk.stops", list, names.length))
  const affected =
    plan.preview?.rollouts.filter((r) => workloads.some((w) => same(w, r.workload))) ?? []
  return affected.length === workloads.length
    ? replaceEffects(t, affected, named).map((row) => row.title)
    : named(names, (list) => t("restartAll.gap", list))
}

/** Why the plan asks, one sentence per reason; for one change, those its own sentence leaves out. */
function reasonsSaid(t: Translate, plan: Plan, ask: Asked, named: Named): string | undefined {
  const [first] = ask.changes
  const one = ask.changes.length === 1 ? first : undefined
  const said = (plan.decision?.reasons ?? []).flatMap(({ reason, workloads = [] }) => {
    if (reason === "interrupts" || reason === "stops")
      return one || workloads.length === 0 ? [] : stoppedSaid(t, plan, reason, workloads, named)
    if (one && own[reason]?.includes(one.op)) return []
    return sentences[reason](t, ask, plan) ?? []
  })
  return said.length > 0 ? t("common.sentences", said) : undefined
}

/** Whether data stays, where that is not obvious. */
function costOf(t: Translate, ask: Asked, plan: Plan, mountsOf: MountsOf): string | undefined {
  const touched = ask.changes.flatMap((c) =>
    c.op === "restart" || c.op === "scale" ? [c.workload] : [],
  )
  const keeping = touched.filter((w) => mountsOf(w).length > 0)
  const [one] = keeping
  if (!one || losesDisks(plan.preview?.dataLoss ?? [])) return undefined
  return touched.length === 1
    ? t("plan.cost.dataStaysOne", one.name, t("common.list", mountsOf(one)))
    : t("plan.cost.dataStays", keeping.length)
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

/** The button's words; `decision` is the plan's, which tells an isolating policy from one that
 * lets traffic in. */
export function actionOf(t: Translate, ask: Asked, decision?: Reasons): string {
  const [change] = ask.changes
  if (!change) return t("plan.apply")
  if (ask.summary) return ask.summary.action
  const many = manyAction(t, ask.changes)
  if (many) return many
  return actionOfChange(t, change, ask.changes, decision)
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
    case "Recycle":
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
