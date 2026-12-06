import type { Schemas } from "@/api/client"
import { serviceId, statusOf, type Health, type Role, type Service } from "@/model/service"

export type Owner = Schemas.Owner

interface Reference {
  uid?: string
  controller?: boolean
}

type References = readonly Record<string, unknown>[] | null | undefined

const controllerOf = (references: References) =>
  (references as readonly Reference[] | null | undefined)?.find((r) => r.controller === true)

const uidOf = (owner: Owner) => owner.metadata.uid as string | undefined

export const ownerName = (owner: Owner) => (owner.metadata.name as string | undefined) ?? ""

export const ownerCreatedAt = (owner: Owner) =>
  owner.metadata.creationTimestamp as string | undefined

/** `k8up.io` of `k8up.io/v1`; `core` for `v1`. */
export const apiGroup = (owner: Owner) =>
  owner.apiVersion.includes("/") ? owner.apiVersion.split("/")[0] : "core"

type Chain = (references: References) => Owner[]

/** The owners above an object, nearest first, along its controller references. */
function chains(owners: readonly Owner[]): Chain {
  const byUid = new Map(owners.flatMap((owner) => (uidOf(owner) ? [[uidOf(owner), owner]] : [])))
  return (references) => {
    const chain: Owner[] = []
    let next = controllerOf(references)
    while (next?.uid) {
      const owner = byUid.get(next.uid)
      if (!owner || chain.includes(owner)) break
      chain.push(owner)
      next = controllerOf(owner.metadata.ownerReferences as References)
    }
    return chain
  }
}

export const ownerChain = (service: Service, owners: readonly Owner[]): Owner[] =>
  chains(owners)(service.ownerReferences)

/** The workloads that the owner with document id `id` controls, such as the Job a K8up
 * `Backup` runs; none when the document names no such owner. */
export function controlledBy(services: Service[], owners: readonly Owner[], id: string): Service[] {
  const uid = owners.find((owner) => owner.id === id)?.metadata.uid as string | undefined
  if (!uid) return []
  return services.filter((service) => controllerOf(service.ownerReferences)?.uid === uid)
}

export interface Entry {
  service: Service
  /** The owner whose only workload this is: they share one row. */
  run?: Owner
  /** A run older than the newest of its kind. */
  older?: boolean
}

export interface Root {
  /** Absent for a workload that no object in the document controls. */
  owner?: Owner
  /** The workload that stands for the root: its health and row. */
  lead: Service
  /** The workloads under the owner, newest run first. */
  entries: Entry[]
}

export const rootHealth = (root: Root): Health =>
  root.owner ? root.owner.rollup : statusOf(root.lead).health

const rootName = (root: Root) => (root.owner ? ownerName(root.owner) : root.lead.name)

const strength: Role[] = ["web", "data", "internal", "worker", "job"]

const byStrength = (a: Service, b: Service) =>
  strength.indexOf(a.role) - strength.indexOf(b.role) || a.name.localeCompare(b.name)

const workloadApi = /^(apps|batch)\/v1$/

/** A Zeabur Builder build, which its service's Deployments tab shows. */
const isBuild = (owner: Owner) =>
  owner.kind === "BuildRun" && owner.apiVersion.startsWith("builder.zeabur.com/")

function entriesOf(listed: Entry[]): Entry[] {
  const newest = new Map<string, string>()
  for (const { run } of listed) {
    const created = run && ownerCreatedAt(run)
    if (run && created && created > (newest.get(run.kind) ?? "")) newest.set(run.kind, created)
  }
  return listed
    .map((entry) =>
      entry.run
        ? { ...entry, older: ownerCreatedAt(entry.run) !== newest.get(entry.run.kind) }
        : entry,
    )
    .toSorted(
      (a, b) =>
        Number(!a.run) - Number(!b.run) ||
        (b.run ? (ownerCreatedAt(b.run) ?? "") : "").localeCompare(
          a.run ? (ownerCreatedAt(a.run) ?? "") : "",
        ) ||
        a.service.name.localeCompare(b.service.name),
    )
}

/** An owner the server puts on a tab of what it serves, such as a backup schedule and its runs:
 * not a root of its own. */
const onTab = (owner: Owner) => owner.capability != null

/**
 * The objects at the top of the project's controller chains that hold a workload. A workload
 * another workload controls (a CronJob's run) folds into it; builds, and owners that belong on a
 * tab such as backups, are left out.
 */
export function projectRoots(services: Service[], owners: readonly Owner[]): Root[] {
  const chainOf = chains(owners)
  const workloads = new Set(services.map(serviceId))
  const isWorkload = (owner: Owner) =>
    workloadApi.test(owner.apiVersion) &&
    workloads.has(serviceId({ kind: owner.kind, name: ownerName(owner) }))
  const children = new Map<string, number>()
  for (const service of services) {
    const uid = controllerOf(service.ownerReferences)?.uid
    if (uid) children.set(uid, (children.get(uid) ?? 0) + 1)
  }
  /** The owner whose only workload this is, when it is not the root. */
  const runOf = ([near, ...above]: Owner[]): { run?: Owner } =>
    near && above.length > 0 && children.get(uidOf(near) ?? "") === 1 ? { run: near } : {}
  const plain: Root[] = []
  const under = new Map<Owner, Entry[]>()
  for (const service of services) {
    const chain = chainOf(service.ownerReferences)
    if (chain.some((owner) => isWorkload(owner) || isBuild(owner) || onTab(owner))) continue
    const top = chain.at(-1)
    if (!top) {
      plain.push({ lead: service, entries: [] })
      continue
    }
    under.set(top, [...(under.get(top) ?? []), { service, ...runOf(chain) }])
  }
  const owned = [...under].map(([owner, listed]) => ({
    owner,
    lead: listed.map((entry) => entry.service).toSorted(byStrength)[0] as Service,
    entries: entriesOf(listed),
  }))
  return [...plain, ...owned]
}

/** A row of the services list: a root, or a database an operator runs. */
export type Listed = { root: Root; database?: never } | { database: Schemas.Database; root?: never }

export interface ListedGroup {
  key: string
  /** The group label, or absent for the rows in no group. */
  name?: string
  items: Listed[]
}

/** A root's group: its lead's, else the first of its workloads that has one. */
const groupOf = (root: Root): string =>
  root.lead.group ?? root.entries.find((entry) => entry.service.group)?.service.group ?? ""

const listedGroup = (item: Listed) => (item.root ? groupOf(item.root) : (item.database.group ?? ""))

const listedName = (item: Listed) => (item.root ? rootName(item.root) : item.database.name)

/** The roots and databases by group (`zeabur.com/group`, else `app.kubernetes.io/part-of`), by
 * name in each, the rows in no group last. */
export function groupListed(
  roots: Root[],
  databases: readonly Schemas.Database[] = [],
): ListedGroup[] {
  const groups = new Map<string, Listed[]>()
  for (const item of [
    ...roots.map((root) => ({ root })),
    ...databases.map((database) => ({ database })),
  ])
    groups.set(listedGroup(item), [...(groups.get(listedGroup(item)) ?? []), item])
  return [...groups.entries()]
    .toSorted(([a], [b]) => (a === "" ? 1 : b === "" ? -1 : a.localeCompare(b)))
    .map(([key, list]) => ({
      key,
      ...(key ? { name: key } : {}),
      items: list.toSorted((a, b) => listedName(a).localeCompare(listedName(b))),
    }))
}
