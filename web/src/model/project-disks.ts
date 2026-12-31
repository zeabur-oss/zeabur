// The disks of a project: one for what each service mounts, one for each database, and the ones
// that are left.
import type { Schemas } from "@/api/client"
import { listItems } from "@/lib/status"
import {
  claimsOf,
  healthRank,
  serviceTitle,
  type Claim,
  type Project,
  type Service,
} from "@/model/service"
import { claimMounts, claimBehind, databaseFill, volumeFill } from "@/model/volume-use"
import { diskOf, onlyServer, placeOf, sharesServer, uidOf, type Disk } from "@/model/disk"
import { classNamed, type ProjectStorage } from "@/model/storage"
import type { DatabaseSummary } from "@/model/databases"

type VolumeUsage = Schemas.VolumeUsage

/** A service as the lists of disks name it. */
export type DiskService = Pick<
  Service,
  "kind" | "name" | "displayName" | "appName" | "dataStore" | "role"
>

/** What a list says of a disk; a disk of a project read whole has more. */
export type ListedDisk = { key: string; disk: Disk } & (
  | { kind: "service"; users: DiskService[]; mount: Pick<Schemas.Mount, "mountPath"> }
  | {
      kind: "database"
      database: Pick<DatabaseSummary, "name" | "engine" | "provider" | "unmanaged">
    }
  | LooseDisk
)

/** A disk of no service or database that is known. */
interface LooseDisk {
  kind: "other"
  /** Whether a Pod mounts it now; absent when that could not be read. */
  mounted?: boolean
  /** Since when no Pod uses it, when the cluster records that. */
  unusedSince?: string
  /** It can be deleted. Said only of a disk of a project read whole. */
  removable?: boolean
}

export type ProjectDisk = { key: string; disk: Disk } & (
  | { kind: "service"; users: Service[]; container: string; mount: Schemas.Mount }
  | { kind: "database"; database: DatabaseSummary }
  | LooseDisk
)

export interface ProjectDisksSource {
  /** Without the workloads of databases. */
  project: Pick<Project, "services">
  /** The claims of the whole project, database workloads included. */
  whole: Pick<Project, "services" | "resources">
  storage?: ProjectStorage
  databases: readonly DatabaseSummary[]
  usage: readonly VolumeUsage[]
  /** Whether every workload, database and claim that could hold or use a disk was read. */
  complete: boolean
}

export function projectDisks(source: ProjectDisksSource): ProjectDisk[] {
  const claims = new Map(claimsOf(source.whole).map((c) => [c.name, c]))
  const stored = new Map((listItems(source.storage?.claims) ?? []).map((c) => [c.claim, c]))
  const names = [...new Set([...claims.keys(), ...stored.keys()])]
  const mounted = serviceDisks(source, names)
  const covered = new Set(mounted.flatMap((d) => d.disk.claims))
  const owned = source.databases.flatMap((database) => {
    const mine = database.claims.filter((claim) => !covered.has(claim))
    if (mine.length === 0) return []
    for (const claim of mine) covered.add(claim)
    return [databaseDisk(source, database, mine)]
  })
  const left = names
    .filter((name) => !covered.has(name))
    .map((name) => looseDisk(source, name, claims.get(name)))
  return [...mounted, ...owned, ...left].toSorted(diskOrder)
}

/** One for each set of claims a service mounts; services that share one are its users. */
function serviceDisks({ project, storage, usage }: ProjectDisksSource, names: string[]) {
  const disks = new Map<string, ProjectDisk & { kind: "service" }>()
  for (const service of project.services)
    for (const { container, mount } of claimMounts(service)) {
      const disk = diskOf(storage, service, mount, volumeFill(usage, service, mount))
      // Replicas the storage read does not list are still the service's.
      const behind = names.filter((name) => claimBehind(service, mount, name))
      const claims = [...new Set([...disk.claims, ...behind])].toSorted()
      // A StatefulSet's claims are its own, though others' templates have the same names.
      const owner = service.kind === "StatefulSet" ? service.name : ""
      const key = `${owner}/${claims.join()}`
      const shared = disks.get(key)
      if (shared) shared.users.push(service)
      else
        disks.set(key, {
          key,
          kind: "service",
          disk: { ...disk, claims },
          users: [service],
          container,
          mount,
        })
    }
  return [...disks.values()]
}

/** The disk behind the claims an operator made for a database or an object store. */
export function ownedDisk(
  storage: ProjectStorage | undefined,
  usage: readonly VolumeUsage[],
  { claims, ...asked }: { claims: string[]; storageClass?: string | null; storage?: string | null },
): Disk {
  const stored = (listItems(storage?.claims) ?? []).filter((c) => claims.includes(c.claim))
  const storageClass = classNamed(storage, asked.storageClass ?? stored[0]?.storageClass)
  return {
    claims,
    storageClass,
    unlimited: sharesServer(stored, storageClass),
    size: asked.storage ?? undefined,
    fill: databaseFill(usage, claims),
    place: placeOf(stored, storageClass),
  }
}

const databaseDisk = (
  { storage, usage }: ProjectDisksSource,
  database: DatabaseSummary,
  claims: string[],
): ProjectDisk => ({
  key: claims.join(),
  kind: "database",
  database,
  disk: ownedDisk(storage, usage, { ...database, claims }),
})

function looseDisk(
  { storage, usage, complete }: ProjectDisksSource,
  name: string,
  claim: Claim | undefined,
): ProjectDisk {
  const stored = listItems(storage?.claims)?.filter((c) => c.claim === name) ?? []
  const storageClass = classNamed(storage, classOf(stored[0], claim))
  const mounted = stored[0]?.mounted ?? undefined
  return {
    key: name,
    kind: "other",
    mounted,
    unusedSince: stored[0]?.unusedSince ?? undefined,
    removable: complete && nobodyHolds(stored[0], claim),
    disk: {
      claims: [name],
      uid: uidOf(stored),
      storageClass,
      unlimited: sharesServer(stored, storageClass),
      size: sizeOf(stored[0], claim),
      // A replica that no service runs can mount it, so it can be measured.
      fill: databaseFill(usage, [name]),
      place: placeOf(stored, storageClass),
    },
  }
}

/** No Pod mounts it, and no other object owns or names it. What was not read counts as held. */
const nobodyHolds = (stored: Schemas.ClaimStorage | undefined, claim: Claim | undefined) =>
  stored?.mounted === false && stored.owned === false && claim?.orphan === true

const classOf = (stored: Schemas.ClaimStorage | undefined, claim: Claim | undefined) =>
  stored?.storageClass ?? claim?.storageClass

const sizeOf = (stored: Schemas.ClaimStorage | undefined, claim: Claim | undefined) =>
  stored?.capacity ?? claim?.size ?? undefined

/** The name a person knows a disk by: its services', its database's, else its claim's. */
export function diskName(shown: ListedDisk, titleOf: (service: DiskService) => string): string {
  if (shown.kind === "service") return shown.users.map(titleOf).join(", ")
  if (shown.kind === "database") return shown.database.name
  return shown.disk.claims.join()
}

/** No service or database that is known uses it, and no Pod mounts it now. */
export const withoutPod = (shown: ListedDisk): boolean =>
  shown.kind === "other" && shown.mounted === false

/** What needs someone first, what no Pod uses last. */
export function diskOrder(a: ListedDisk, b: ListedDisk): number {
  return (
    Number(withoutPod(a)) - Number(withoutPod(b)) ||
    healthRank[a.disk.fill?.health ?? "idle"] - healthRank[b.disk.fill?.health ?? "idle"] ||
    diskName(a, serviceTitle).localeCompare(diskName(b, serviceTitle))
  )
}

/** The disks that are full or close to it. One that shares its server's room is not full itself. */
export const fullDisks = (disks: readonly ProjectDisk[]) =>
  disks.filter(({ disk }) => !disk.unlimited && disk.fill?.health === "fail")

/** The one server whose room every disk shares, when that is so. */
export function sharedServer(disks: readonly Pick<ListedDisk, "disk">[]): string | undefined {
  const server = onlyServer(disks[0]?.disk.place)
  return server !== undefined &&
    disks.every(({ disk }) => disk.unlimited && onlyServer(disk.place) === server)
    ? server
    : undefined
}
