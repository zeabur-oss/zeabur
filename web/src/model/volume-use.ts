// How full a service's volumes are. For a claim template the fullest replica counts.
import type { Schemas } from "@/api/client"
import { providerState, unreadError, type ProviderState } from "@/lib/status"
import { diskShare } from "@/model/node-health"
import { claimOf, type Health, type Service } from "@/model/service"

type VolumeUsage = Schemas.VolumeUsage
type Mount = Schemas.Mount

/** Each claim the service mounts once, with the container that mounts it. */
export function claimMounts(service: Service): { container: string; mount: Mount }[] {
  const seen = new Set<string>()
  return service.containers
    .filter((c) => !c.init)
    .flatMap((c) => c.mounts.map((mount) => ({ container: c.name, mount })))
    .filter(({ mount }) => {
      if (mount.kind !== "PersistentVolumeClaim" || seen.has(claimOf(mount))) return false
      seen.add(claimOf(mount))
      return true
    })
}

export interface VolumeFill {
  claim: string
  capacityBytes: number
  /** Taken: what is no longer free to write, so it reaches the capacity when writes fail. */
  takenBytes: number
  share: number
  health: Health
  /** Replicas whose claims were measured. */
  replicas: number
}

/** Whether nothing more fits: SeaweedFS makes its volumes read-only [at 1% free].
 *
 * [at 1% free]: https://github.com/seaweedfs/seaweedfs/blob/master/weed/command/volume.go */
export const isFull = ({ share }: Pick<VolumeFill, "share">) => share >= 0.99

export type MissingReason = Exclude<ProviderState, "installed"> | "not-collected"

/** Why some of `fills` are missing: the store was not read, or it holds nothing for them. */
export function missingReason(
  volumes: Schemas.VolumeUsageList["volumes"],
  fills: readonly (VolumeFill | undefined)[],
): MissingReason | undefined {
  if (fills.every(Boolean)) return undefined
  const state = providerState(unreadError(volumes))
  return state === "installed" ? "not-collected" : state
}

/** A plain claim always has its own object reference. A template points at the first
 * replica's claim, or has no object yet. */
export function claimBehind(
  { kind, name }: Pick<Service, "kind" | "name">,
  mount: Mount,
  claim: string,
): boolean {
  const template = mount.claimName
  if (kind !== "StatefulSet" || !template || mount.object?.name === template)
    return claim === claimOf(mount)
  const prefix = `${template}-${name}-`
  return claim.startsWith(prefix) && /^(0|[1-9]\d*)$/.test(claim.slice(prefix.length))
}

/** The fullest claim behind one mount, or nothing when none was measured. */
export const volumeFill = (
  items: readonly VolumeUsage[],
  service: Pick<Service, "kind" | "name">,
  mount: Mount,
): VolumeFill | undefined =>
  fullestOf(items.filter((item) => claimBehind(service, mount, item.claim)))

/** The fullest of a database's claims, or nothing when none was measured. */
export const databaseFill = (items: readonly VolumeUsage[], claims: readonly string[]) =>
  fullestOf(items.filter((item) => claims.includes(item.claim)))

function fullestOf(mine: readonly VolumeUsage[]): VolumeFill | undefined {
  const fullest = mine
    .map((item) => ({ item, share: diskShare(item) ?? 0 }))
    .toSorted((a, b) => b.share - a.share)[0]
  if (!fullest) return undefined
  const { item, share } = fullest
  return {
    claim: item.claim,
    capacityBytes: item.capacityBytes,
    takenBytes: Math.max(0, item.capacityBytes - item.availableBytes),
    share,
    health: item.health,
    replicas: new Set(mine.map((m) => m.claim)).size,
  }
}
