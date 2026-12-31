// The disks of a project, or of the whole cluster, as the server found them: whose each is, and
// which claims are behind it. Where its data is and how full it is come from those claims.
import type { Schemas } from "@/api/client"
import { listItems } from "@/lib/status"
import { healthRank, serviceTitle, type Service } from "@/model/service"
import { databaseFill } from "@/model/volume-use"
import { onlyServer, placeOf, sharesServer, uidOf, type Disk } from "@/model/disk"
import { classNamed, type ProjectStorage } from "@/model/storage"
import type { DatabaseSummary } from "@/model/databases"

type VolumeUsage = Schemas.VolumeUsage
type Storage = Pick<ProjectStorage, "classes" | "claims">

/** A service as the lists of disks name it. */
export type DiskService = Pick<
  Service,
  "kind" | "name" | "displayName" | "appName" | "dataStore" | "role"
>

/** What a list says of a disk. */
export type ListedDisk = { key: string; disk: Disk } & (
  | {
      kind: "service"
      users: DiskService[]
      /** Where the first of them mounts it. */
      mount: { container: string; mountPath: string }
    }
  | {
      kind: "database"
      database: Pick<DatabaseSummary, "name" | "engine" | "provider" | "unmanaged">
    }
  /** Of no service or database that is known. */
  | {
      kind: "other"
      /** Whether a Pod mounts it now; absent when that could not be read. */
      mounted?: boolean
      /** Since when no Pod uses it, when the cluster records that. */
      unusedSince?: string
      /** It can be deleted. Said only of a disk of a project. */
      removable?: boolean
    }
)

/** The disks of a project, with the `services` they are for. */
export const projectDisks = (
  found: readonly Schemas.Disk[],
  services: readonly Service[],
  storage: Storage | undefined,
  usage: readonly VolumeUsage[],
): ListedDisk[] =>
  found
    .map((disk) =>
      listedDisk(disk, storage, usage, (user) => serviceOf(services, user) ?? userOf(user)),
    )
    .toSorted(diskOrder)

export function listedDisk(
  found: Schemas.Disk,
  storage: Storage | undefined,
  usage: readonly VolumeUsage[],
  named: (user: Schemas.DiskUser) => DiskService = userOf,
): ListedDisk {
  const { key, claims, usedBy } = found
  const disk = ownedDisk(storage, usage, { ...found, storage: found.size })
  if (usedBy.type === "service")
    return { key, kind: "service", disk, users: usedBy.users.map(named), mount: usedBy }
  if (usedBy.type === "database") return { key, kind: "database", disk, database: usedBy }
  const [stored] = storedOf(storage, claims)
  return {
    key,
    kind: "other",
    disk,
    mounted: stored?.mounted ?? undefined,
    unusedSince: stored?.unusedSince ?? undefined,
    // Its claims are read apart, so a Pod may have come since.
    removable: usedBy.removable && stored?.mounted === false,
  }
}

/** The first service that uses the disk, among `services`, and how it mounts it. */
export function mountOf(shown: ListedDisk, services: readonly Service[]) {
  if (shown.kind !== "service") return undefined
  const [user] = shown.users
  const service = user && serviceOf(services, user)
  const { container, mountPath } = shown.mount
  const mounts = service?.containers.find((c) => c.name === container)?.mounts
  const mount = mounts?.find((m) => m.mountPath === mountPath)
  return service && mount && { service, container, mount }
}

const serviceOf = (services: readonly Service[], user: Pick<Service, "kind" | "name">) =>
  services.find(({ kind, name }) => kind === user.kind && name === user.name)

/** The list does not say what a service is for, so its icon is that of its kind. */
const userOf = (user: Schemas.DiskUser): DiskService => ({
  ...user,
  role: user.kind === "Job" || user.kind === "CronJob" ? "job" : "worker",
})

const storedOf = (storage: Storage | undefined, claims: readonly string[]) =>
  (listItems(storage?.claims) ?? []).filter((c) => claims.includes(c.claim))

/** The disk behind `claims`, of the class and size that their owner asks for. */
export function ownedDisk(
  storage: Storage | undefined,
  usage: readonly VolumeUsage[],
  {
    claims,
    ...asked
  }: {
    claims: string[]
    storageClass?: string | null
    storage?: string | null
    node?: string | null
  },
): Disk {
  const stored = storedOf(storage, claims)
  const storageClass = classNamed(storage, asked.storageClass ?? stored[0]?.storageClass)
  return {
    claims,
    uid: uidOf(stored),
    storageClass,
    unlimited: sharesServer(stored, storageClass),
    size: asked.storage ?? undefined,
    fill: databaseFill(usage, claims),
    place: placeOf(stored, storageClass, asked.node ?? undefined),
  }
}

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
export const fullDisks = (disks: readonly ListedDisk[]) =>
  disks.filter(({ disk }) => !disk.unlimited && disk.fill?.health === "fail")

/** The one server whose room every disk shares, when that is so. */
export function sharedServer(disks: readonly Pick<ListedDisk, "disk">[]): string | undefined {
  const server = onlyServer(disks[0]?.disk.place)
  return server !== undefined &&
    disks.every(({ disk }) => disk.unlimited && onlyServer(disk.place) === server)
    ? server
    : undefined
}
