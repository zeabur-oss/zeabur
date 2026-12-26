// Placement decides what belongs to each service and how its objects are connected.
import type { Schemas } from "@/api/client"
import { objectKey, refId, sameRef, type Ref } from "@/lib/objects"

export type Placement = Schemas.PlacementDocument
export type Placed = Schemas.PlacedObject
/** Where the objects API has it; `undefined` when the cluster does not serve its kind. */
export function keyOf({ object, apiVersion, resource }: Placed): string | undefined {
  if (!resource) return undefined
  const version = apiVersion.split("/").at(-1) ?? apiVersion
  return objectKey({ group: object.group, version, resource, name: object.name })
}

/** What a project's objects are listed under: services, databases, object stores and what an
 * operator runs. A disk is listed with the service that mounts it. */
export const rootsOf = (placement: Placement): Placed[] =>
  placement.objects.filter((o) => {
    const kind = rootKind(o)
    return kind !== undefined && kind !== "volume"
  })

/** What the object itself is, when others belong to it. */
const rootKind = (placed: Placed): Schemas.PlacementRootKind | undefined =>
  placed.roots.find((r) => !r.rule && sameRef(r.object, placed.object))?.kind

/** The objects that belong to nothing, with the reason. */
export const unplacedOf = (placement: Placement) =>
  placement.objects.filter((o): o is Placed & { unplaced: Schemas.Unplaced } => !!o.unplaced)

/** The root itself, then every object that belongs to it. */
export function membersOf(placement: Placement, root: Ref): Placed[] {
  const own = placement.objects.filter((o) => sameRef(o.object, root))
  return [
    ...own,
    ...placement.objects.filter(
      (o) => !sameRef(o.object, root) && o.roots.some((r) => sameRef(r.object, root)),
    ),
  ]
}

/** The names of what else uses the object: a change of it reaches them too. */
export const alsoUsedBy = (placed: Placed, root: Ref | undefined): string[] => [
  ...new Set(
    placed.roots
      .filter(
        (r) => r.kind !== "volume" && r.rule && r.rule !== "owner" && r.rule !== "throughOwner",
      )
      .filter((r) => !root || !sameRef(r.object, root))
      .map((r) => r.object.name),
  ),
]

/** What an object is for, which names it on the page. */
export type Purpose =
  | "domain"
  | "address"
  | "runs"
  | "database"
  | "storage"
  | "variables"
  | "sharedVariables"
  | "files"
  | "config"
  | "login"
  | "registryLogin"
  | "secretVariables"
  | "secretFiles"
  | "certificate"
  | "secret"
  | "disk"
  | "backup"
  | "backupSchedule"
  | "restore"
  | "scaling"
  | "availability"
  | "other"

const workloads = new Set(["Deployment", "StatefulSet", "DaemonSet", "CronJob", "Job"])

const byKind: Record<string, Purpose> = {
  "networking.k8s.io/Ingress": "domain",
  "gateway.networking.k8s.io/HTTPRoute": "domain",
  "/Service": "address",
  "/PersistentVolumeClaim": "disk",
  "autoscaling/HorizontalPodAutoscaler": "scaling",
  "keda.sh/ScaledObject": "scaling",
  "policy/PodDisruptionBudget": "availability",
}

/** Kinds that several operators name alike. */
const byName: Record<string, Purpose> = {
  Backup: "backup",
  Schedule: "backupSchedule",
  ScheduledBackup: "backupSchedule",
  BackupSchedule: "backupSchedule",
  Restore: "restore",
}

const byRoot: Partial<Record<Schemas.PlacementRootKind, Purpose>> = {
  database: "database",
  objectStore: "storage",
}

const known = ({ group, kind }: Ref): Purpose | undefined =>
  byKind[`${group}/${kind}`] ?? (workloads.has(kind) ? "runs" : undefined)

export function purposeOf(placement: Placement, placed: Placed): Purpose {
  const { object } = placed
  const kind = rootKind(placed)
  const purpose = known(object) ?? (kind && byRoot[kind])
  if (purpose) return purpose
  if (object.group !== "") return byName[object.kind] ?? "other"
  const uses = new Set(placement.relations.filter((r) => sameRef(r.to, object)).map((r) => r.kind))
  if (object.kind === "ConfigMap") return configPurpose(placed, uses)
  return object.kind === "Secret" ? secretPurpose(placed, uses) : "other"
}

type Uses = ReadonlySet<Schemas.RelationKind>

const asVariables = (uses: Uses) => uses.has("envReference") || uses.has("envImport")

function configPurpose(placed: Placed, uses: Uses): Purpose {
  if (!asVariables(uses)) return uses.has("volume") ? "files" : "config"
  return alsoUsedBy(placed, undefined).length > 1 ? "sharedVariables" : "variables"
}

function secretPurpose(placed: Placed, uses: Uses): Purpose {
  if (loginOf(placed)) return "login"
  if (uses.has("imagePullSecret")) return "registryLogin"
  if (uses.has("route")) return "certificate"
  if (asVariables(uses)) return "secretVariables"
  return uses.has("volume") ? "secretFiles" : "secret"
}

/** The database or object store that a Secret signs in to. */
export const loginOf = (placed: Placed): Ref | undefined =>
  placed.object.kind === "Secret"
    ? placed.roots.find((r) => r.kind === "database" || r.kind === "objectStore")?.object
    : undefined

/** What each relation needs a Secret for, and anything else. */
const needs: Partial<Record<Schemas.RelationKind, [secret: Purpose, other: Purpose]>> = {
  route: ["certificate", "other"],
  imagePullSecret: ["registryLogin", "other"],
  envReference: ["secretVariables", "variables"],
  envImport: ["secretVariables", "variables"],
  volume: ["secretFiles", "files"],
}

/** What a relation needs an object for that is not there or was not read. */
const absentPurpose = (relation: Schemas.RelationKind, ref: Ref): Purpose =>
  known(ref) ?? needs[relation]?.[ref.kind === "Secret" ? 0 : 1] ?? "other"

interface Generated {
  kind: "Pod" | "Job"
  count: number
}

/** What the root runs. A CronJob runs Jobs, and its Pods are theirs. The Jobs of another root, such
 * as the set-up of a database, stand only while it has no Pods. */
export function generatedOf(members: readonly Placed[], root: Ref): Generated | undefined {
  const generated = members.flatMap((m) => m.generated ?? [])
  const count = (kind: string) =>
    generated.filter((g) => g.kind === kind).reduce((sum, g) => sum + g.count, 0)
  const kinds = root.kind === "CronJob" ? (["Job", "Pod"] as const) : (["Pod", "Job"] as const)
  for (const kind of kinds) if (count(kind) > 0) return { kind, count: count(kind) }
}

export interface ObjectRow {
  ref: Ref
  purpose: Purpose
  placed?: Placed
  absent?: "missing" | "unknown"
  generated?: Generated
  child?: boolean
}

const sections = ["traffic", "running", "variablesAndFiles", "data"] as const
type Section = (typeof sections)[number]

const sectionOf: Record<Purpose, Section> = {
  domain: "traffic",
  address: "traffic",
  certificate: "traffic",
  runs: "running",
  database: "running",
  storage: "running",
  scaling: "running",
  availability: "running",
  other: "running",
  disk: "data",
  backup: "data",
  backupSchedule: "data",
  restore: "data",
  variables: "variablesAndFiles",
  sharedVariables: "variablesAndFiles",
  secretVariables: "variablesAndFiles",
  config: "variablesAndFiles",
  files: "variablesAndFiles",
  login: "variablesAndFiles",
  registryLogin: "variablesAndFiles",
  secretFiles: "variablesAndFiles",
  secret: "variablesAndFiles",
}

function groupRows<K>(rows: Iterable<ObjectRow>, key: (row: ObjectRow) => K) {
  const groups = new Map<K, ObjectRow[]>()
  for (const row of rows) {
    const id = key(row)
    const group = groups.get(id)
    if (group) group.push(row)
    else groups.set(id, [row])
  }
  return groups
}

export function groupsOf(placement: Placement, root: Ref) {
  const members = membersOf(placement, root)
  const rows = new Map<string, ObjectRow>()
  for (const placed of members) {
    const ref = placed.object
    rows.set(refId(ref), { ref, placed, purpose: purposeOf(placement, placed) })
  }
  const parents = new Map<string, string>()
  for (const { from, to, kind, target } of placement.relations) {
    const source = refId(from)
    const id = refId(to)
    if (!rows.get(source)?.placed) continue
    if (target !== "found" && !rows.has(id))
      rows.set(id, { ref: to, purpose: absentPurpose(kind, to), absent: target })
    if (kind === "owner" || kind === "throughOwner") parents.set(source, id)
    if (kind === "route" && to.kind === "Secret" && !parents.has(id)) parents.set(id, source)
  }
  const generated = generatedOf(members, root)
  if (generated) rows.set("generated", { ref: root, purpose: "runs", generated })
  const groups = groupRows(rows.values(), (row) => sectionOf[row.purpose])
  return sections.flatMap((section) => {
    const items = groups.get(section)
    return items ? [{ section, rows: underOwners(items, parents) }] : []
  })
}

function underOwners(items: ObjectRow[], parents: Map<string, string>) {
  const ids = new Set(items.map((row) => refId(row.ref)))
  const parentOf = (row: ObjectRow) => {
    if (row.generated) return undefined
    const parent = parents.get(refId(row.ref))
    return parent && ids.has(parent) ? parent : undefined
  }
  const children = groupRows(items, parentOf)
  const ordered: ObjectRow[] = []
  const seen = new Set<ObjectRow>()
  const add = (row: ObjectRow, child = false) => {
    if (seen.has(row)) return
    seen.add(row)
    ordered.push({ ...row, child })
    if (!row.generated) for (const next of children.get(refId(row.ref)) ?? []) add(next, true)
  }
  const top = children.get(undefined) ?? []
  for (const row of top.toSorted(
    (a, b) => Number(a.purpose === "address") - Number(b.purpose === "address"),
  ))
    add(row)
  // Even a cycle of owner references must leave every object reachable.
  for (const row of items) add(row)
  return ordered
}

/** One field that ties an object to another. */
export interface Reason {
  /** The object that holds the field, such as the pod template's own object. */
  holder: Ref
  field: string
  /** The object at the other end. */
  other: Ref
  /** The object itself holds the field. */
  own: boolean
}

/** The fields that tie `ref` to the other objects of `root`. */
export function reasonsOf(placement: Placement, ref: Ref, root: Ref | undefined): Reason[] {
  const inside = root && new Set(membersOf(placement, root).map((m) => refId(m.object)))
  const isOwner = ({ kind }: Schemas.ObjectRelation) => kind === "owner" || kind === "throughOwner"
  // What an object uses says more than what made it.
  const relations = placement.relations.toSorted((a, b) => Number(isOwner(a)) - Number(isOwner(b)))
  return relations.flatMap((r) => {
    const own = sameRef(r.from, ref)
    const other = own ? r.to : r.from
    if (!own && !sameRef(r.to, ref)) return []
    if (inside && !inside.has(refId(other))) return []
    return r.fieldPaths.map((field) => ({ holder: r.heldBy ?? r.from, field, other, own }))
  })
}

/** Whether the object's name or kind holds `query`. */
export const matches = ({ object }: Placed, query: string) =>
  `${object.name} ${object.kind}`.toLowerCase().includes(query)
