// Which servers a service may use: the choice as the drawer edits it, and what it leads to.
import type { Schemas } from "@/api/client"

export type Choice = Schemas.ServerChoice
type Server = Schemas.ServiceServer
type Servers = Schemas.ServiceServers

/** The workloads whose servers a person can choose. */
export const placedKinds = {
  Deployment: { group: "apps", resource: "deployments" },
  StatefulSet: { group: "apps", resource: "statefulsets" },
  CronJob: { group: "batch", resource: "cronjobs" },
} as const

export const isPlacedKind = (kind: string): kind is keyof typeof placedKinds =>
  Object.hasOwn(placedKinds, kind)

export interface ServersForm {
  by: "servers" | "labels"
  /** Every server that is not reserved, those that join later too. */
  all: boolean
  /** Servers by name; with `all`, only the reserved ones count. */
  ticked: string[]
  labels: Record<string, string>
  otherwise: Schemas.Otherwise
}

export function serversForm(choice: Choice): ServersForm {
  const form: ServersForm = {
    by: "servers",
    all: false,
    ticked: [],
    labels: {},
    otherwise: "wait",
  }
  switch (choice.type) {
    case "all":
      return { ...form, all: true, ticked: choice.reserved ?? [] }
    case "servers":
      return { ...form, ticked: choice.servers, otherwise: choice.otherwise }
    case "labels":
      return { ...form, by: "labels", labels: choice.labels, otherwise: choice.otherwise }
  }
}

const reservedOf = (servers: Server[]) => servers.filter((s) => s.reserved).map((s) => s.name)

export function serversChoice(form: ServersForm, servers: Server[]): Choice {
  const { otherwise, labels } = form
  if (form.by === "labels") return { type: "labels", labels, otherwise }
  if (!form.all) return { type: "servers", servers: form.ticked.toSorted(), otherwise }
  const reserved = new Set(reservedOf(servers))
  return { type: "all", reserved: form.ticked.filter((name) => reserved.has(name)).toSorted() }
}

const hasLabels = (server: Server, labels: Record<string, string>) =>
  Object.entries(labels).every(([key, value]) => server.labels[key] === value)

export function isTaken(server: Server, form: ServersForm): boolean {
  if (form.by === "labels")
    return Object.keys(form.labels).length > 0 && hasLabels(server, form.labels)
  return form.ticked.includes(server.name) || (form.all && !server.reserved)
}

/** One server ticked or not. Ticking the last one is not "All servers", which includes the ones
 * that join later. */
export function tickServer(
  form: ServersForm,
  servers: Server[],
  name: string,
  on: boolean,
): ServersForm {
  const before = servers.filter((s) => isTaken(s, form)).map((s) => s.name)
  const gone = form.ticked.filter((n) => !servers.some((s) => s.name === n))
  const others = [...before, ...gone].filter((n) => n !== name)
  const ticked = on ? [...others, name] : others
  const open = servers.filter((s) => !s.reserved)
  return { ...form, all: form.all && open.every((s) => ticked.includes(s.name)), ticked }
}

/** All servers, or none of them; the reserved ones stay as they are. */
export function tickAll(form: ServersForm, servers: Server[], all: boolean): ServersForm {
  const reserved = reservedOf(servers)
  return { ...form, all, ticked: form.ticked.filter((name) => reserved.includes(name)) }
}

export function toggleLabel(form: ServersForm, key: string, value: string): ServersForm {
  const { [key]: now, ...rest } = form.labels
  return { ...form, labels: now === value ? rest : { ...rest, [key]: value } }
}

/** Each label of the servers once. */
export function labelsOf(servers: Server[]): [string, string][] {
  const found = new Map(
    servers.flatMap((s) =>
      Object.entries(s.labels).map(([key, value]) => [`${key}=${value}`, [key, value] as const]),
    ),
  )
  return [...found.entries()]
    .toSorted(([a], [b]) => a.localeCompare(b))
    .map(([, [key, value]]) => [key, value])
}

/** All servers, with none of the reserved ones. */
export const isPlain = (choice: Choice) => choice.type === "all" && !choice.reserved?.length

export const isEmpty = (form: ServersForm) =>
  form.by === "labels"
    ? Object.keys(form.labels).length === 0
    : !form.all && form.ticked.length === 0

export function sameChoice(a: Choice, b: Choice): boolean {
  const text = (choice: Choice) => {
    switch (choice.type) {
      case "all":
        return JSON.stringify([choice.reserved?.toSorted()])
      case "servers":
        return JSON.stringify([choice.servers.toSorted(), choice.otherwise])
      case "labels":
        return JSON.stringify([
          Object.entries(choice.labels).toSorted(([x], [y]) => x.localeCompare(y)),
          choice.otherwise,
        ])
    }
  }
  return a.type === b.type && text(a) === text(b)
}

/** What a choice leads to. `names` are the servers it is about. */
export interface Conclusion {
  type: "data" | "unmatched" | "any" | "only" | "prefer"
  names: string[]
  /** `any`: whether `names` can be used too, or are left out as reserved. */
  included?: boolean
  /** `unmatched`: the server with the data, which the service cannot use. */
  apart?: string
}

export function concludes({ servers, dataOn, everywhere }: Servers, form: ServersForm): Conclusion {
  const names = servers.filter((s) => isTaken(s, form)).map((s) => s.name)
  const all = form.by === "servers" && form.all
  const wait = all || form.otherwise === "wait"
  if (dataOn) {
    const anywhere = all || !wait
    const usable = servers.some(
      (s) => s.name === dataOn && (isTaken(s, form) || (anywhere && (everywhere || !s.reserved))),
    )
    return usable
      ? { type: "data", names: [dataOn] }
      : { type: "unmatched", names: [], apart: dataOn }
  }
  if (names.length === 0) return { type: "unmatched", names }
  if (all) {
    const reserved = reservedOf(servers)
    const included = reserved.filter((name) => names.includes(name))
    return included.length > 0
      ? { type: "any", names: included, included: true }
      : { type: "any", names: reserved, included: false }
  }
  return { type: wait ? "only" : "prefer", names }
}

/** Where the data is did not read, so it may keep the service on one server. */
export const isDataUnknown = ({ dataOn, errors }: Servers) => !dataOn && errors.length > 0

/** There is no other server to choose, and the data is not on one that left the cluster. */
export const isOnlyServer = ({ servers, dataOn }: Servers) =>
  servers.length < 2 && (!dataOn || servers.some(({ name }) => name === dataOn))

/** The choice of the form, when it is one and differs from what the cluster has. */
export function changedChoice({ servers, choice }: Servers, form: ServersForm): Choice | undefined {
  if (isEmpty(form)) return undefined
  const next = serversChoice(form, servers)
  return choice && sameChoice(choice, next) ? undefined : next
}

/** Whether the form names some of the servers, so it matters what happens without them. */
export const namesSome = ({ dataOn }: Servers, form: ServersForm) =>
  !dataOn && !isEmpty(form) && (form.by === "labels" || !form.all)

/** The data keeps the service on its server, and the choice allows that server: nothing to change. */
export function isSettled({ servers, dataOn }: Servers, form: ServersForm): boolean {
  const server = servers.find(({ name }) => name === dataOn)
  return server !== undefined && isTaken(server, form)
}

export const canUseLabels = ({ dataOn, servers }: Servers, form: ServersForm) =>
  !dataOn && (form.by === "labels" || labelsOf(servers).length > 0)
