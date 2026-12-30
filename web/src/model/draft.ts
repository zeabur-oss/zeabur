// Edits gathered on a service's Networking, Variables and Settings tabs before one plan: which
// part each belongs to, and how a later edit of the same thing replaces an earlier one.
import type { Schemas } from "@/api/client"
import type { DraftPart } from "@/lib/page-places"

type Change = Schemas.Change

const PARTS: Partial<Record<Change["op"], DraftPart>> = {
  env: "variables",
  data: "variables",
  addDomain: "networking",
  renameDomain: "networking",
  removeDomain: "networking",
  certificate: "networking",
  redirect: "networking",
  basicAuth: "networking",
  ipAllow: "networking",
  maintenance: "networking",
  errorPages: "networking",
  errorPageHtml: "networking",
  pageServer: "networking",
  addVolume: "storage",
  expandVolume: "storage",
  editMount: "storage",
  removeVolume: "storage",
  scale: "compute",
  resources: "compute",
  probe: "health-checks",
  startCommand: "security",
  editTask: "schedule",
  setServiceDisplayName: "display-name",
  autoUpdate: "updates",
  securityProfile: "security",
  configReload: "security",
}

export function partOf(change: Change): DraftPart | undefined {
  return PARTS[change.op]
}

/** The parts in the order of the tabs. */
export const partOrder: DraftPart[] = [
  "networking",
  "variables",
  "build",
  "images",
  "updates",
  "compute",
  "health-checks",
  "storage",
  "schedule",
  "security",
  "display-name",
]

/** Whether every change of an ask waits in the draft rather than being planned at once. */
export const draftable = (changes: readonly Change[]) =>
  changes.length > 0 && changes.every((c) => partOf(c) !== undefined)

const workloadKey = (w: Schemas.WorkloadRef) => `${w.kind}/${w.name}`

type Keys = { [Op in Change["op"]]?: (change: Extract<Change, { op: Op }>) => string }

const domainKey = (route: { name: string }, host: string) => `domain:${route.name}/${host}`
const hostKey = (change: { op: string; route: { name: string }; hostname: string }) =>
  `${change.op}:${change.route.name}/${change.hostname}`
const routeKey = (change: { op: string; route: { name: string } }) =>
  `${change.op}:${change.route.name}`
const mountKey = (change: { workload: Schemas.WorkloadRef; mountPath: string }) =>
  `mount:${workloadKey(change.workload)}:${change.mountPath}`

/** Two changes with one key edit the same thing: the later one stands. */
const keys: Keys = {
  env: (c) => `env:${workloadKey(c.workload)}:${c.container ?? ""}`,
  data: (c) => `data:${c.kind}/${c.name}/${c.resourceVersion ?? ""}`,
  scale: (c) => `scale:${workloadKey(c.workload)}`,
  resources: (c) => `resources:${workloadKey(c.workload)}:${c.container ?? ""}`,
  probe: (c) => `probe:${workloadKey(c.workload)}:${c.container ?? ""}:${c.probe}`,
  startCommand: (c) => `startCommand:${workloadKey(c.workload)}:${c.container ?? ""}`,
  addDomain: (c) => `domain:${c.hostname}`,
  removeDomain: (c) => domainKey(c.route, c.hostname),
  renameDomain: (c) => domainKey(c.route, c.from),
  certificate: hostKey,
  redirect: hostKey,
  maintenance: hostKey,
  basicAuth: routeKey,
  ipAllow: routeKey,
  errorPages: routeKey,
  errorPageHtml: (c) => c.op,
  pageServer: (c) => c.op,
  editTask: (c) => `editTask:${c.cronJob}`,
  setServiceDisplayName: (c) => `setServiceDisplayName:${workloadKey(c.workload)}`,
  autoUpdate: (c) => `autoUpdate:${workloadKey(c.workload)}`,
  securityProfile: (c) => `securityProfile:${workloadKey(c.workload)}`,
  configReload: (c) => `configReload:${workloadKey(c.workload)}`,
  expandVolume: (c) => `expand:${c.claim}`,
  editMount: mountKey,
  removeVolume: mountKey,
}

const keyOf = (change: Change) => (keys[change.op] as ((c: Change) => string) | undefined)?.(change)

/** A later edit of these keeps the fields it leaves out. */
const MERGED = new Set<Change["op"]>(["errorPageHtml", "pageServer", "editTask"])

function combine(before: Change, after: Change): Change {
  if (before.op === "env" && after.op === "env") {
    const names = new Set(after.changes.map((e) => e.name))
    return {
      ...after,
      changes: [...before.changes.filter((e) => !names.has(e.name)), ...after.changes],
    }
  }
  if (before.op === "data" && after.op === "data") {
    const keys = new Set(after.changes.map((e) => e.key))
    return {
      ...after,
      changes: [...before.changes.filter((e) => !keys.has(e.key)), ...after.changes],
    }
  }
  if (before.op === after.op && MERGED.has(after.op)) return { ...before, ...after } as Change
  return after
}

export function mergeChanges(staged: readonly Change[], added: readonly Change[]): Change[] {
  const result = [...staged]
  for (const change of added) {
    const key = keyOf(change)
    const at = key === undefined ? -1 : result.findIndex((c) => keyOf(c) === key)
    if (at === -1) result.push(change)
    else result[at] = combine(result[at] as Change, change)
  }
  return result
}

/** Edits, as a person counts them: each variable or key is one, and an object made for another
 * edit to use is none. */
export const editCount = (changes: readonly Change[]) =>
  changes.reduce((n, c) => {
    if (c.op === "create") return n
    return n + (c.op === "env" || c.op === "data" ? c.changes.length : 1)
  }, 0)

const equal = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b)

/** What is left of `now` once the changes `applied` had: what was staged or changed since. */
export function leftAfter(now: readonly Change[], applied: readonly Change[]): Change[] {
  const less = (change: Change, before: Change): Change[] => {
    if (equal(change, before)) return []
    if (change.op === "env" && before.op === "env") {
      const changes = change.changes.filter((e) => !before.changes.some((b) => equal(e, b)))
      return changes.length > 0 ? [{ ...change, changes }] : []
    }
    if (change.op === "data" && before.op === "data") {
      const changes = change.changes.filter((e) => !before.changes.some((b) => equal(e, b)))
      return changes.length > 0 ? [{ ...change, changes }] : []
    }
    return [change]
  }
  return now.flatMap((change) => {
    const key = keyOf(change)
    const before = applied.find((c) => (key === undefined ? equal(c, change) : keyOf(c) === key))
    return before ? less(change, before) : [change]
  })
}

/** The staged changes less those `dropped` stands for. */
export function dropChanges(staged: readonly Change[], dropped: readonly Change[]): Change[] {
  const keys = new Set(dropped.map(keyOf).filter((k) => k !== undefined))
  return staged.filter((c) => {
    const key = keyOf(c)
    return key === undefined ? !dropped.includes(c) : !keys.has(key)
  })
}

export type DomainEdit =
  | Extract<Change, { op: "addDomain" }>
  | Extract<Change, { op: "renameDomain" }>
  | Extract<Change, { op: "removeDomain" }>

/** The staged domain edits of a workload: domains to add, and edits of its routes' hosts by
 * `route/host`. */
export function stagedDomains(
  changes: readonly Change[],
  workload: Schemas.WorkloadRef,
  routes: readonly string[],
): { added: Extract<Change, { op: "addDomain" }>[]; edits: Map<string, DomainEdit> } {
  const added: Extract<Change, { op: "addDomain" }>[] = []
  const edits = new Map<string, DomainEdit>()
  for (const change of changes)
    if (change.op === "addDomain") {
      if (workloadKey(change.workload) === workloadKey(workload)) added.push(change)
    } else if (change.op === "removeDomain" || change.op === "renameDomain") {
      if (!routes.includes(change.route.name)) continue
      const host = change.op === "removeDomain" ? change.hostname : change.from
      edits.set(`${change.route.name}/${host}`, change)
    }
  return { added, edits }
}

/** The staged changes of a domain's certificate, redirect, password, allow list and pages drawers
 * that touch `host` of `route`. A password, an allow list and error pages are the whole route's. */
export function stagedSettings(
  changes: readonly Change[],
  route: string,
  host: string | undefined,
): Change[] {
  return changes.filter((change) => {
    switch (change.op) {
      case "certificate":
      case "redirect":
      case "maintenance":
        return change.route.name === route && change.hostname === host
      case "basicAuth":
      case "ipAllow":
      case "errorPages":
        return change.route.name === route
      default:
        return false
    }
  })
}
