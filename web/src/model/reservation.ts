// The form that says who can use a server, and the one for its labels.
import type { Schemas } from "@/api/client"

type Workload = Schemas.NodeWorkload
type Service = Schemas.ReservationService

export const workloadKey = ({ namespace, group, kind, name }: Workload) =>
  `${namespace}/${group}/${kind}/${name}`
export const workloadName = ({ namespace, name }: Workload) => `${namespace}/${name}`

export interface ReservationForm {
  /** The services ticked, by `workloadKey`. */
  ticked: ReadonlySet<string>
  /** Services listed because the person added them. */
  added: ReadonlySet<string>
}

export type Who = "all" | "chosen" | "builds"

/** Who can use the server now. */
export function whoNow({ builds, reserved }: Pick<Schemas.NodeView, "builds" | "reserved">): Who {
  if (builds) return "builds"
  return reserved ? "chosen" : "all"
}

/** Every build waits for a server for builds, and there is none. */
export const buildsWait = (builds: Schemas.Reservation["builds"]) =>
  builds?.only === true && builds.servers.length === 0

/** The services that stay on a server for builds until they are placed again. */
export const stayingHere = (services: Service[]) =>
  services.filter((s) => s.here && s.fixed?.type !== "everywhere").map((s) => s.workload)

/** The processors of the other servers that can't run what `node` builds. */
export const otherArchitectures = (
  node: Pick<Schemas.NodeView, "name" | "architecture">,
  servers: Pick<Schemas.NodeView, "name" | "architecture">[],
) =>
  [...new Set(servers.map((s) => s.architecture))]
    .filter((architecture) => architecture && architecture !== node.architecture)
    .sort()

/** The form as the server is now. One that is open starts with what runs on it ticked. */
export function reservationForm(reserved: boolean, services: Service[]): ReservationForm {
  const ticked = services.filter((s) => s.allowed || (!reserved && s.here && !s.fixed))
  return { ticked: new Set(ticked.map((s) => workloadKey(s.workload))), added: new Set() }
}

/** The tick of a service. One that is not chosen here shows what its own settings allow now. */
export const isTicked = ({ workload, fixed, allowed }: Service, form: ReservationForm): boolean =>
  fixed ? allowed : form.ticked.has(workloadKey(workload))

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

export function tick(form: ReservationForm, workload: Workload, on: boolean): ReservationForm {
  const ticked = new Set(form.ticked)
  if (on) ticked.add(workloadKey(workload))
  else ticked.delete(workloadKey(workload))
  return { ...form, ticked }
}

/** Ticks or clears every service of the list that is chosen here. */
export function allowAll(services: Service[], form: ReservationForm, on: boolean): ReservationForm {
  return listed(services, form)
    .filter((s) => !s.fixed)
    .reduce((next, s) => tick(next, s.workload, on), form)
}

export function add(form: ReservationForm, workload: Workload): ReservationForm {
  return { ...tick(form, workload, true), added: new Set(form.added).add(workloadKey(workload)) }
}

/** What the form asks for. The plan itself says which services that are not chosen here can still use
 * the server. */
export const reservationRequest = (
  services: Service[],
  form: ReservationForm,
): Schemas.ReservationRequest => ({
  type: "chosen",
  services: services.filter((s) => !s.fixed && isTicked(s, form)).map((s) => s.workload),
})

/** Whether the form asks a reserved server for other services than it has now. */
export const isChanged = (services: Service[], form: ReservationForm) =>
  JSON.stringify(reservationRequest(services, form)) !==
  JSON.stringify(reservationRequest(services, reservationForm(true, services)))

/** What a label may be called, and its value, as Kubernetes accepts them. */
const WORD = /^[A-Za-z0-9]([-A-Za-z0-9_.]{0,61}[A-Za-z0-9])?$/
const DOMAIN = /^[a-z0-9]([-a-z0-9]*[a-z0-9])?(\.[a-z0-9]([-a-z0-9]*[a-z0-9])?)*$/

export function validKey(key: string): boolean {
  const slash = key.indexOf("/")
  if (slash < 0) return WORD.test(key)
  const domain = key.slice(0, slash)
  return domain.length <= 253 && DOMAIN.test(domain) && WORD.test(key.slice(slash + 1))
}

const validValue = (value: string) => value === "" || WORD.test(value)

export const labelText = (key: string, value: string) => (value ? `${key}=${value}` : key)

/** A row of the labels form. */
export interface LabelRow {
  id: number
  key: string
  value: string
}

const isEmpty = ({ key, value }: LabelRow) => key === "" && value === ""

/** The domains whose labels Kubernetes and its distributions write, and that of the label for
 * builds; the form does not show them. */
const SYSTEM = /(^|\.)(kubernetes\.io|k8s\.io|k3s\.io|rke2\.io|cattle\.io|builder\.zeabur\.com)\//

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

/** What to ask the server for, or nothing while the form says what is so already. */
export function nextReservation({
  who,
  now,
  builds,
  services,
  form,
}: {
  who: Who
  now: Who
  builds: Schemas.Reservation["builds"]
  services: Service[] | undefined
  form: ReservationForm | undefined
}): Schemas.ReservationRequest | undefined {
  // Zeabur Builder does not say what the servers say: the same choice again sets it.
  const again = buildsWait(builds) || (now === "builds" && builds?.only === false)
  if (who !== "chosen") return who !== now || again ? { type: who } : undefined
  if (!services || !form) return undefined
  if (now === "chosen" && !isChanged(services, form)) return undefined
  return reservationRequest(services, form)
}
