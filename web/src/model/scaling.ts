// How KEDA scales a service, as a form edits it: the hours when it has more replicas, and the
// changes that save them.
import type { Reading, Schemas } from "@/api/client"
import { isNotInstalled } from "@/lib/status"

type Rule = Schemas.ScalingRule
type Trigger = Schemas.ScaleTrigger

/** Whether some rule or autoscaler may be missing from what was read. */
export function rulesUnread(read: Reading<Schemas.ProjectScaling>) {
  if (read.state !== "known") return read.state === "failed"
  const { error, errors } = read.data
  return read.stale || errors.length > 0 || (!!error && !isNotInstalled(error))
}

export function scalingFor(data: Schemas.ProjectScaling | undefined, service: Schemas.WorkloadRef) {
  const matches = (w: Schemas.WorkloadRef) => w.kind === service.kind && w.name === service.name
  return {
    rule: data?.items.find((r) => matches(r.workload)),
    horizontal: data?.horizontal.some(matches) ?? false,
  }
}

/** What sets a service's replicas. Another service's rule may be unread when this one is known. */
export function scalingRule(read: Reading<Schemas.ProjectScaling>, service: Schemas.WorkloadRef) {
  const found = scalingFor(read.state === "known" ? read.data : undefined, service)
  return { ...found, unread: !found.rule && !found.horizontal && rulesUnread(read) }
}

/** The days a schedule starts on, as cron has them, and the days it ends on after midnight. */
const DAYS = {
  daily: ["*", "*"],
  weekdays: ["1-5", "2-6"],
  weekend: ["0,6", "0,1"],
} as const
export type Days = keyof typeof DAYS
export const dayChoices = Object.keys(DAYS) as Days[]

/** The hours of some days, in minutes past midnight, and the replicas during them. */
export interface Hours {
  days: Days
  from: number
  to: number
  zone: string
  replicas: string
}

export interface Scaling {
  /** The replicas while nothing asks for more. */
  otherwise: string
  maximum: string
  hours: Hours[]
  /** The triggers the form does not edit. */
  others: Trigger[]
  /** What a rule with an idle count goes to once a trigger is active; kept while `otherwise` is
   * that idle count. */
  woken?: { idle: string; minimum: number }
}

/** Whether the hours end on the next day. */
export const overnight = ({ from, to }: Pick<Hours, "from" | "to">) => to <= from

const at = (minute: number, days: string) => `${minute % 60} ${Math.floor(minute / 60)} * * ${days}`

export const triggerOf = (hours: Hours): Trigger => ({
  type: "cron",
  metadata: {
    timezone: hours.zone.trim(),
    start: at(hours.from, DAYS[hours.days][0]),
    end: at(hours.to, DAYS[hours.days][overnight(hours) ? 1 : 0]),
    desiredReplicas: hours.replicas.trim(),
  },
})

function minuteOf(cron: string | undefined): number | undefined {
  const [, minute, hour] = /^(\d{1,2}) (\d{1,2}) /.exec(cron ?? "") ?? []
  return minute === undefined || hour === undefined ? undefined : Number(hour) * 60 + Number(minute)
}

/** The hours of a `cron` trigger, when it is exactly what `triggerOf` writes for them. */
export function hoursOf(trigger: Trigger): Hours | undefined {
  const { start, end, timezone: zone = "", desiredReplicas: replicas = "" } = trigger.metadata
  const from = minuteOf(start)
  const to = minuteOf(end)
  if (from === undefined || to === undefined) return undefined
  const same = JSON.stringify(sorted(trigger))
  return dayChoices
    .map((days) => ({ days, from, to, zone, replicas }))
    .find((hours) => JSON.stringify(sorted(triggerOf(hours))) === same)
}

const sorted = ({ metadata, ...rest }: Trigger) => ({
  ...rest,
  metadata: Object.entries(metadata).toSorted(([a], [b]) => a.localeCompare(b)),
})

/** The replicas while nothing asks for more. */
export const lowest = (rule: Rule) => rule.idle ?? rule.minimum

export function scalingOf(rule: Rule | undefined, replicas: number): Scaling {
  if (!rule) return { otherwise: String(replicas), maximum: "", hours: [], others: [] }
  const triggers = rule.triggers.map((trigger) => ({ trigger, hours: hoursOf(trigger) }))
  const { idle, minimum } = rule
  return {
    ...(idle === undefined ? {} : { woken: { idle: String(idle), minimum } }),
    otherwise: String(lowest(rule)),
    maximum: String(rule.maximum),
    hours: triggers.flatMap(({ hours }) => hours ?? []),
    others: triggers.flatMap(({ trigger, hours }) => (hours ? [] : [trigger])),
  }
}

const count = (text: string, least: number) =>
  /^\d+$/.test(text.trim()) && Number(text) >= least && Number(text) <= 1000

function validZone(zone: string): boolean {
  try {
    return zone.trim() !== "" && Boolean(new Intl.DateTimeFormat("en", { timeZone: zone.trim() }))
  } catch {
    return false
  }
}

export const hoursProblems = (hours: Hours) => ({
  to: hours.from === hours.to,
  replicas: !count(hours.replicas, 1),
  zone: !validZone(hours.zone),
})

/** The most replicas that the form's own numbers ask for. */
export const asked = ({ otherwise, hours, woken }: Scaling) =>
  Math.max(
    woken?.idle === otherwise ? woken.minimum : 1,
    Number(otherwise),
    ...hours.map((h) => Number(h.replicas)),
  )

export const scalingProblems = (scaling: Scaling) => ({
  otherwise: !count(scaling.otherwise, 0),
  // Only other triggers can ask for more than the hours do.
  maximum:
    scaling.others.length > 0 &&
    !(count(scaling.maximum, 1) && Number(scaling.maximum) >= asked(scaling)),
})

export const scalingValid = (scaling: Scaling) =>
  !Object.values(scalingProblems(scaling)).some(Boolean) &&
  !scaling.hours.some((hours) => Object.values(hoursProblems(hours)).some(Boolean))

const RESOURCE = { group: "keda.sh", version: "v1alpha1", resource: "scaledobjects" }

const DAY = 24 * 60
const WEEK = 7 * DAY
const DAY_NUMBERS: Record<Days, number[]> = {
  daily: [0, 1, 2, 3, 4, 5, 6],
  weekdays: [1, 2, 3, 4, 5],
  weekend: [0, 6],
}

/** When the hours start and end, in minutes of the week. */
const spans = ({ days, from, to }: Hours) =>
  DAY_NUMBERS[days].map((day) => {
    const start = day * DAY + from
    return [start, start + (to > from ? to - from : to - from + DAY)] as const
  })

/** Whether two hours share a minute. Hours of different zones are not compared: the clocks between
 * them can change. */
const overlap = (a: Hours, b: Hours) =>
  a.zone === b.zone &&
  spans(a).some(([start, end]) =>
    spans(b).some(([from, to]) =>
      // The last day of a week can end in the next one.
      [-WEEK, 0, WEEK].some((shift) => start < to + shift && from + shift < end),
    ),
  )

/** The most replicas that run during the hours at `index`: other hours at the same time can ask
 * for more, and there are never fewer than at other times. */
export const mostDuring = (
  { hours, otherwise }: Pick<Scaling, "hours" | "otherwise">,
  index: number,
) => {
  const own = hours[index]
  if (!own) return Number(otherwise)
  return Math.max(
    Number(otherwise),
    ...hours.filter((other) => other === own || overlap(own, other)).map((h) => Number(h.replicas)),
  )
}

/** The one time zone of all hours; undefined when they differ. */
export const zoneOf = (hours: readonly Hours[]) =>
  hours.every((h) => h.zone === hours[0]?.zone) ? hours[0]?.zone : undefined

export const sameHours = (a: readonly Hours[], b: readonly Hours[]) =>
  JSON.stringify(a.map(triggerOf)) === JSON.stringify(b.map(triggerOf))

const triggersOf = ({ hours, others }: Scaling) => [...hours.map(triggerOf), ...others]

/** The most replicas of the rule after an edit. Where only hours ask for more it follows them when
 * the edit asks for another number, and a larger one that was set elsewhere stays. */
function maximumAfter(rule: Rule, before: Scaling, after: Scaling): number {
  if (after.others.length > 0) return Number(after.maximum)
  const least = asked(before)
  const most = asked(after)
  if (most === least) return rule.maximum
  return rule.maximum === least ? most : Math.max(rule.maximum, most)
}

/** The fields of the rule's spec that an edit changes. */
function editedSpec(rule: Rule, before: Scaling, after: Scaling) {
  const maxReplicaCount = maximumAfter(rule, before, after)
  return {
    ...(after.otherwise === before.otherwise
      ? {}
      : { minReplicaCount: Number(after.otherwise), idleReplicaCount: null }),
    ...(maxReplicaCount === rule.maximum ? {} : { maxReplicaCount }),
    ...(sameHours(before.hours, after.hours) ? {} : { triggers: triggersOf(after) }),
  }
}

/** The changes that save `after`. Without a trigger the rule goes, and the service keeps
 * `otherwise`. */
export function scalingChanges(
  workload: Schemas.WorkloadRef,
  rule: Rule | undefined,
  /** The replicas the service has now. */
  replicas: number,
  after: Scaling,
  /** The names other rules of the project have. */
  taken: readonly string[],
): Schemas.Change[] {
  if (!rule) return triggersOf(after).length > 0 ? [newRule(workload, after, taken)] : []
  const { name } = rule
  const spec = editedSpec(rule, scalingOf(rule, replicas), after)
  if (spec.triggers?.length === 0) {
    const otherwise = Number(after.otherwise)
    const remove = { op: "delete" as const, resource: RESOURCE, name }
    return replicas === otherwise
      ? [remove]
      : [remove, { op: "scale", workload, replicas: otherwise }]
  }
  if (Object.keys(spec).length === 0) return []
  const yaml = JSON.stringify({ spec })
  return [{ op: "edit", resource: RESOURCE, name, specOnly: true, yaml }]
}

function newRule(
  { kind, name }: Schemas.WorkloadRef,
  after: Scaling,
  taken: readonly string[],
): Schemas.Change {
  return {
    op: "create",
    object: {
      apiVersion: "keda.sh/v1alpha1",
      kind: "ScaledObject",
      metadata: {
        name: taken.includes(name) ? `${name}-${kind.toLowerCase()}` : name,
        labels: { "app.kubernetes.io/name": name, "zeabur.com/service": name },
      },
      spec: {
        scaleTargetRef: { apiVersion: "apps/v1", kind, name },
        minReplicaCount: Number(after.otherwise),
        maxReplicaCount: after.others.length > 0 ? Number(after.maximum) : asked(after),
        triggers: triggersOf(after),
      },
    },
  }
}
