// What a page says about one disk: how much room it has, where its data is, and which places a new
// one can go. The server says what is known of a class and a claim; nothing here goes by their
// names.
import type { Translate } from "@/i18n"
import type { Schemas } from "@/api/client"
import { listItems } from "@/lib/status"
import { parseQuantity } from "@/lib/amount"
import { claimOf, type Service } from "@/model/service"
import {
  chosenClass,
  classNamed,
  copiesOf,
  offeredClasses,
  placementOf,
  STATIC,
  type ProjectStorage,
  type StorageClass,
} from "@/model/storage"
import { claimBehind, type VolumeFill } from "@/model/volume-use"

export function deleteHint(t: Translate, policy?: string) {
  if (policy === "Delete" || policy === "Retain")
    return t("common.sentences", [
      t("storage.defaultAfterDelete", policy === "Retain"),
      t("disk.delete.hint"),
    ])
  return t("disk.delete.noPolicy")
}

type ClaimStorage = Schemas.ClaimStorage

export type DiskPlace =
  /** Set to keep several copies; `servers` when they are known and the same for all of it.
   * `spread` is on how many servers the copies of the worst part are; absent when only the storage
   * class was read. `across` is every server with a copy of a part. */
  | {
      kind: "copies"
      wanted?: number
      ready?: number
      spread?: number
      servers: string[]
      across: string[]
    }
  /** On this server only; several when each replica has its own. */
  | { kind: "servers"; servers: string[] }
  /** On one server, which is not known. */
  | { kind: "oneServer" }
  /** On the server its first replica will run on. */
  | { kind: "firstUse" }
  /** Tied to no server, and how it is kept is up to its driver. */
  | { kind: "anywhere" }

export interface Disk {
  /** The claims behind it: one, or one for each replica of a StatefulSet. */
  claims: string[]
  /** The uid of its one claim: a claim made again under the name is another disk. */
  uid?: string
  storageClass?: StorageClass
  /** The size it asks for is no limit: it shares the room of its server. */
  unlimited: boolean
  size?: string
  fill?: VolumeFill
  place?: DiskPlace
}

/** The uid of the disk that `claims` are, when it is one claim. */
export const uidOf = (claims: readonly ClaimStorage[]): string | undefined =>
  claims.length === 1 ? (claims[0]?.origin.uid ?? undefined) : undefined

/** Whether the size `claims` ask for is no limit; their class says so while they are not read. */
export const sharesServer = (
  claims: readonly ClaimStorage[],
  storageClass: StorageClass | undefined,
): boolean =>
  claims.length > 0
    ? claims.every((c) => c.ignoresSize ?? storageClass?.ignoresSize ?? false)
    : (storageClass?.ignoresSize ?? false)

/** The disk behind one mount of `service`. */
export function diskOf(
  storage: ProjectStorage | undefined,
  service: Pick<Service, "kind" | "name" | "pods">,
  mount: Schemas.Mount,
  fill?: VolumeFill,
): Disk {
  const known = (listItems(storage?.claims) ?? []).filter((c) =>
    claimBehind(service, mount, c.claim),
  )
  const claims = known.map((c) => c.claim)
  const first = claimOf(mount)
  if (claims.length === 0 && claimBehind(service, mount, first)) claims.push(first)
  const storageClass = classNamed(storage, mount.storageClass)
  return {
    claims,
    uid: uidOf(known),
    storageClass,
    unlimited: sharesServer(known, storageClass),
    size: mount.size ?? undefined,
    fill,
    place: placeOf(known, storageClass, podServer(service)),
  }
}

/** Every replica of a Deployment uses the same disk, so any of them says where it is. */
const podServer = ({ kind, pods }: Pick<Service, "kind" | "pods">) =>
  kind === "StatefulSet" ? undefined : (pods.find((p) => p.node)?.node ?? undefined)

/** Where the data of `claims` is, which are on `storageClass`. */
export function placeOf(
  claims: readonly ClaimStorage[],
  storageClass: StorageClass | undefined,
  podNode?: string,
): DiskPlace | undefined {
  const copied = claims.flatMap((claim) => {
    const copies = copiesOf(claim)
    return copies ? [{ ...copies, servers: claim.longhorn?.nodes ?? [] }] : []
  })
  if (copied.length > 0 && copied.length === claims.length) return copiesPlace(copied)
  if (storageClass?.kind === "replicated")
    return storageClass.copies === 1
      ? { kind: "oneServer" }
      : { kind: "copies", wanted: storageClass.copies ?? undefined, servers: [], across: [] }
  const places = (claims.length > 0 ? claims : [undefined]).map((claim) =>
    placementOf(claim, storageClass, podNode),
  )
  const servers = distinct(places.flatMap((p) => (p?.kind === "node" ? [p.node] : [])))
  if (servers.length > 0) return { kind: "servers", servers }
  const kind = places.find(Boolean)?.kind
  if (kind === "pinned") return { kind: "oneServer" }
  if (kind === "firstUse") return { kind: "firstUse" }
  return kind === "moves" ? { kind: "anywhere" } : undefined
}

const distinct = (names: readonly string[]) => [...new Set(names)].toSorted()

function copiesPlace(
  copied: readonly { ready: number; wanted: number; servers: string[] }[],
): DiskPlace {
  const all = distinct(copied.flatMap((c) => c.servers))
  if (copied.every((c) => c.wanted <= 1))
    return all.length > 0 ? { kind: "servers", servers: all } : { kind: "oneServer" }
  const same = copied.every((c) => distinct(c.servers).join() === all.join())
  // The one with the most copies missing speaks for all.
  const worst = copied.toSorted((a, b) => b.wanted - b.ready - (a.wanted - a.ready))[0]
  return {
    kind: "copies",
    wanted: worst?.wanted,
    ready: worst?.ready,
    spread: Math.min(...copied.map((c) => distinct(c.servers).length)),
    servers: same ? all : [],
    across: all,
  }
}

/** Whether the data can still be used when one server fails; `undefined` when it is not known. */
export function survivesOne(place: DiskPlace | undefined): boolean | undefined {
  if (!place || place.kind === "anywhere") return undefined
  if (place.kind !== "copies") return false
  return place.spread === undefined ? undefined : place.spread > 1
}

/** Whether a part of the data is on `server`, as far as is known. */
export const isOn = (place: DiskPlace | undefined, server: string): boolean =>
  place?.kind === "copies"
    ? place.across.includes(server)
    : place?.kind === "servers" && place.servers.includes(server)

/** The one server that has the data, when it is known. */
export const onlyServer = (place: DiskPlace | undefined): string | undefined =>
  place && "servers" in place && place.servers.length === 1 ? place.servers[0] : undefined

export interface PlaceOption {
  key: string
  kind: "copies" | "one" | "other"
  /** The class a new disk goes on when the person picks this place. */
  storageClass: StorageClass
}

const optionKind = (c: StorageClass): PlaceOption["kind"] =>
  c.kind === "other" ? "other" : c.kind === "local" || c.copies === 1 ? "one" : "copies"

export function placeKey(c: StorageClass): string {
  const kind = optionKind(c)
  if (kind === "one") return kind
  return kind === "copies" ? `copies:${c.copies ?? ""}` : `other:${c.provisioner}`
}

const order = { copies: 0, one: 1, other: 2 } as const

/** The places a new disk can go: one for each kind of place the cluster has, not for each class.
 * The class of a place is the cluster's default, else one whose disks can grow. */
export function placeOptions(storage: ProjectStorage | undefined): PlaceOption[] {
  const options = new Map<string, PlaceOption>()
  const classes = offeredClasses(storage)
    .filter((c) => c.default || c.provisioner !== STATIC)
    .toSorted(
      (a, b) =>
        Number(b.default) - Number(a.default) ||
        Number(b.allowExpansion) - Number(a.allowExpansion),
    )
  for (const storageClass of classes) {
    const key = placeKey(storageClass)
    if (!options.has(key)) options.set(key, { key, kind: optionKind(storageClass), storageClass })
  }
  return [...options.values()].toSorted((a, b) => order[a.kind] - order[b.kind])
}

/** The class to send for a new disk when the person picks none: one that keeps a copy on two servers
 * or more, unless the cluster is known to have only one; else the default. */
export function newDiskClass(storage: ProjectStorage | undefined, servers?: number) {
  const options = placeOptions(storage)
  const copies = servers === 1 ? undefined : options.find((o) => o.kind === "copies")
  // Without a default class a claim that names none waits for ever.
  const place = copies ?? (classNamed(storage, undefined) ? undefined : options[0])
  return chosenClass(storage, place?.storageClass.name)
}

/** The class to send for a new database's disks when the person picks none. With two replicas or
 * more the engine copies the data itself: a local class then, one that can grow first. */
export function databaseClass(
  storage: ProjectStorage | undefined,
  members: number,
  servers?: number,
): string | undefined {
  if (members < 2) return newDiskClass(storage, servers)
  const local = offeredClasses(storage)
    .filter((c) => c.kind === "local" && c.provisioner !== STATIC)
    .toSorted((a, b) => Number(b.allowExpansion) - Number(a.allowExpansion))
  return chosenClass(storage, local[0]?.name)
}

/** The claims behind a disk that ask for less than `size`: each replica's grows with the others.
 * One that is still growing asks for more than it has. */
export function smallerClaims(
  storage: ProjectStorage | undefined,
  claims: readonly string[],
  size: string,
): string[] {
  const wanted = parseQuantity(size) ?? 0
  const sizes = new Map(
    (listItems(storage?.claims) ?? []).map((c) => [c.claim, c.requested ?? c.capacity]),
  )
  const smaller = claims.filter((claim) => {
    const now = parseQuantity(sizes.get(claim) ?? "")
    return now === undefined || now < wanted
  })
  return smaller.length > 0 ? smaller : claims.slice(0, 1)
}
