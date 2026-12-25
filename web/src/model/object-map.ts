// The objects of a service, database or object store, as its map and its list show them: what each
// is for, which row it stands in, and the lines between them. What belongs together and why comes
// from the server's placement; nothing here relates two objects.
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

/** One box: an object, or five or more of one kind, or what the root runs. */
export type Box = { id: string } & (
  | { type: "object"; placed: Placed }
  /** A relation names it, and it does not exist or was not read. */
  | { type: "absent"; ref: Ref; purpose: Purpose; target: "missing" | "unknown" }
  | { type: "group"; kind: string; members: Placed[] }
  /** Its pods, or the runs of a CronJob. */
  | { type: "generated"; kind: "Pod" | "Job"; count: number }
)

export interface ObjectMap {
  /** What a request passes: domains, addresses, the root, its replicas. */
  path: Box[][]
  /** What the root reads and what acts on it. */
  uses: Box[]
  lines: { from: string; to: string }[]
}

const GROUP_FROM = 5
export const GENERATED = "generated"

/** The map of `root`. */
export function mapOf(placement: Placement, root: Ref): ObjectMap {
  const members = membersOf(placement, root)
  const inside = new Set(members.map((m) => refId(m.object)))
  const purpose = new Map(members.map((m) => [refId(m.object), purposeOf(placement, m)]))
  const own = members.filter((m) => sameRef(m.object, root))
  const others = members.filter((m) => !sameRef(m.object, root))
  const are = (wanted: Purpose) => others.filter((m) => purpose.get(refId(m.object)) === wanted)
  const rest = others.filter(
    (m) => !["domain", "address"].includes(purpose.get(refId(m.object)) ?? ""),
  )

  const relations = placement.relations.filter(
    (r) => inside.has(refId(r.from)) && (inside.has(refId(r.to)) || r.target !== "found"),
  )
  const absent = new Map<string, Box>()
  for (const { to, target, kind } of relations) {
    const id = refId(to)
    if (target !== "found" && !inside.has(id) && !absent.has(id))
      absent.set(id, { id, type: "absent", ref: to, purpose: absentPurpose(kind, to), target })
  }

  const path = [
    grouped(are("domain")),
    grouped(are("address")),
    own.map((placed): Box => ({ id: refId(placed.object), type: "object", placed })),
    generatedBox(members, root),
  ].filter((column) => column.length > 0)
  const used = [...grouped(rest), ...absent.values()]
  const lines = linesOf([...path.flat(), ...used], relations, root)
  // What a domain or an address uses stands first, under them.
  const before = new Set(path.flat().map((box) => box.id))
  before.delete(refId(root))
  const isNear = ({ id }: Box) =>
    lines.some(({ from, to }) => (from === id && before.has(to)) || (to === id && before.has(from)))
  const uses = [...used.filter(isNear), ...used.filter((box) => !isNear(box))]
  return { path, uses, lines }
}

/** What the root runs. A CronJob runs Jobs, and its Pods are theirs. The Jobs of another root, such
 * as the set-up of a database, stand only while it has no Pods. */
function generatedBox(members: readonly Placed[], root: Ref): Box[] {
  const generated = members.flatMap((m) => m.generated ?? [])
  const count = (kind: string) =>
    generated.filter((g) => g.kind === kind).reduce((sum, g) => sum + g.count, 0)
  const kinds = root.kind === "CronJob" ? (["Job", "Pod"] as const) : (["Pod", "Job"] as const)
  for (const kind of kinds)
    if (count(kind) > 0) return [{ id: GENERATED, type: "generated", kind, count: count(kind) }]
  return []
}

function grouped(members: Placed[]): Box[] {
  const kinds = new Map<string, Placed[]>()
  for (const placed of members) {
    const id = `${placed.object.group}/${placed.object.kind}`
    kinds.set(id, [...(kinds.get(id) ?? []), placed])
  }
  return [...kinds].flatMap(([id, same]): Box[] =>
    same.length >= GROUP_FROM
      ? [{ id, type: "group", kind: same[0]?.object.kind ?? "", members: same }]
      : same.map((placed) => ({ id: refId(placed.object), type: "object", placed })),
  )
}

/** The relations that a line shows from the object they name to the one that names it: a part
 * hangs from its owner. */
const fromOwner = new Set<Schemas.RelationKind>(["owner", "throughOwner"])

function linesOf(boxes: Box[], relations: Schemas.ObjectRelation[], root: Ref) {
  const boxOf = new Map(
    boxes.flatMap((box) =>
      box.type === "group"
        ? box.members.map((m) => [refId(m.object), box.id] as const)
        : [[box.id, box.id] as const],
    ),
  )
  const lines = new Map<string, { from: string; to: string }>()
  const add = (from: string | undefined, to: string | undefined) => {
    // One line for two objects that name each other, in the direction found first.
    if (from && to && from !== to && !lines.has(`${to} ${from}`))
      lines.set(`${from} ${to}`, { from, to })
  }
  const isAddress = (ref: Ref) => ref.kind === "Service" && ref.group === ""
  for (const relation of relations) {
    const from = boxOf.get(refId(relation.from))
    const to = boxOf.get(refId(relation.to))
    // An address stands before what it leads to, also when that made it.
    if (fromOwner.has(relation.kind) && !isAddress(relation.from)) add(to, from)
    else add(from, to)
  }
  if (boxOf.has(GENERATED)) add(refId(root), GENERATED)
  return [...lines.values()]
}

/** The objects of a map in the order it shows them, for the list beside the editor. */
export const listedOf = ({ path, uses }: ObjectMap): Box[] => [...path.flat(), ...uses]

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
  return placement.relations.flatMap((r) => {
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
