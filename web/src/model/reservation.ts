// The form that says who can use a server, and the one for its labels.
import type { Schemas } from "@/api/client"

type Workload = Schemas.NodeWorkload
type Service = Schemas.ReservationService

export const workloadKey = ({ namespace, kind, name }: Workload) => `${namespace}/${kind}/${name}`
export const workloadName = ({ namespace, name }: Workload) => `${namespace}/${name}`

type Mark = { key: string; value: string }

export interface ReservationForm {
  who: "all" | "chosen"
  /** The services ticked, by `workloadKey`. */
  ticked: ReadonlySet<string>
  /** Services listed because the person added them. */
  added: ReadonlySet<string>
  /** The replicas of the others leave at once. */
  now: boolean
  /** A taint of the person's own; absent for the one Zeabur names after the server. */
  mark: Mark | undefined
  /** `mark` before the person changes it. */
  markNow: Mark | undefined
}

/** The form as the server is now. One that is open starts with what runs on it ticked. */
export function reservationForm({ taint, services }: Schemas.Reservation): ReservationForm {
  const ticked = services.filter((s) => s.allowed || (!taint && s.here && !s.fixed))
  const mark = taint && !taint.own ? { key: taint.key, value: taint.value } : undefined
  return {
    who: taint ? "chosen" : "all",
    ticked: new Set(ticked.map((s) => workloadKey(s.workload))),
    added: new Set(),
    now: taint?.now ?? false,
    mark,
    markNow: mark,
  }
}

/** Whether the service is to use the server. One that is not chosen here follows its own settings,
 * which may not allow another taint. */
export function isTicked({ workload, fixed, allowed }: Service, form: ReservationForm): boolean {
  if (!fixed) return form.ticked.has(workloadKey(workload))
  const { mark, markNow } = form
  const sameMark = mark?.key === markNow?.key && mark?.value === markNow?.value
  return fixed.type === "everywhere" || (allowed && sameMark)
}

/** The services with a row of their own: those added, those permitted already, the rest here. */
export function listed(services: Service[], form: ReservationForm): Service[] {
  const added = (s: Service) => form.added.has(workloadKey(s.workload))
  return [
    ...services.filter(added),
    ...services.filter((s) => s.allowed && !added(s)),
    ...services.filter((s) => s.here && !s.allowed && !added(s)),
  ]
}

/** Those a person can still add. */
export const addable = (services: Service[], form: ReservationForm) =>
  services.filter(
    (s) => !s.here && !s.allowed && !s.fixed && !form.added.has(workloadKey(s.workload)),
  )

/** The services on the server that are not to stay. */
export const unticked = (services: Service[], form: ReservationForm) =>
  services.filter((s) => s.here && !isTicked(s, form))

export function tick(form: ReservationForm, workload: Workload, on: boolean): ReservationForm {
  const ticked = new Set(form.ticked)
  if (on) ticked.add(workloadKey(workload))
  else ticked.delete(workloadKey(workload))
  return { ...form, ticked }
}

export function add(form: ReservationForm, workload: Workload): ReservationForm {
  return { ...tick(form, workload, true), added: new Set(form.added).add(workloadKey(workload)) }
}

export function reservationRequest(
  services: Service[],
  form: ReservationForm,
): Schemas.ReservationRequest {
  if (form.who === "all") return { type: "all" }
  return {
    type: "chosen",
    services: services.filter((s) => isTicked(s, form)).map((s) => s.workload),
    now: form.now,
    taint: form.mark,
  }
}

/** Whether the form asks for something else than what is there now. */
export const isChanged = (now: Schemas.Reservation, form: ReservationForm) =>
  JSON.stringify(reservationRequest(now.services, form)) !==
  JSON.stringify(reservationRequest(now.services, reservationForm(now)))

/** What a label or a taint may be called, and its value, as Kubernetes accepts them. */
const WORD = /^[A-Za-z0-9]([-A-Za-z0-9_.]{0,61}[A-Za-z0-9])?$/
const DOMAIN = /^[a-z0-9]([-a-z0-9]*[a-z0-9])?(\.[a-z0-9]([-a-z0-9]*[a-z0-9])?)*$/

export function validKey(key: string): boolean {
  const slash = key.indexOf("/")
  if (slash < 0) return WORD.test(key)
  const domain = key.slice(0, slash)
  return domain.length <= 253 && DOMAIN.test(domain) && WORD.test(key.slice(slash + 1))
}

export const validValue = (value: string) => value === "" || WORD.test(value)

export const validForm = ({ who, mark }: ReservationForm) =>
  who === "all" || !mark || (validKey(mark.key) && validValue(mark.value))

export const labelText = (key: string, value: string) => (value ? `${key}=${value}` : key)

/** A row of the labels form. */
export interface LabelRow {
  id: number
  key: string
  value: string
}

const isEmpty = ({ key, value }: LabelRow) => key === "" && value === ""

/** The domains whose labels Kubernetes and its distributions write; the form does not show them. */
const SYSTEM = /(^|\.)(kubernetes\.io|k8s\.io|k3s\.io|rke2\.io|cattle\.io)\//

export type LabelProblem = "key" | "value" | "twice" | "system"

export function labelProblem(row: LabelRow, rows: LabelRow[]): LabelProblem | undefined {
  if (isEmpty(row)) return undefined
  if (!validKey(row.key)) return "key"
  if (SYSTEM.test(row.key)) return "system"
  if (!validValue(row.value)) return "value"
  return rows.some((other) => other.id < row.id && other.key === row.key) ? "twice" : undefined
}

/** What the rows change in the labels `now`. */
export function labelChange(
  now: Record<string, string>,
  rows: LabelRow[],
): Required<Schemas.NodeLabelsRequest> {
  const wanted = new Map(rows.filter((row) => !isEmpty(row)).map(({ key, value }) => [key, value]))
  return {
    set: Object.fromEntries([...wanted].filter(([key, value]) => now[key] !== value)),
    remove: Object.keys(now).filter((key) => !wanted.has(key)),
  }
}

/** The labels of the other servers under a name the rows do not have yet. */
export function labelsElsewhere(
  others: Pick<Schemas.NodeView, "labels">[],
  rows: LabelRow[],
): [string, string][] {
  const used = new Set(rows.map(({ key }) => key))
  const found = new Map(
    others
      .flatMap((node) => Object.entries(node.labels))
      .filter(([key]) => !used.has(key))
      .map(([key, value]) => [`${key}=${value}`, [key, value] as [string, string]]),
  )
  return [...found.values()].sort(([a], [b]) => a.localeCompare(b))
}
