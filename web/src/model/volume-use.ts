// How full a service's volumes are, from the kubelets' volume metrics in the metrics store. A
// StatefulSet's mount names a claim template (`data`); each replica has its own claim
// (`data-db-0`), and the fullest one counts.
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

/** Whether `claim` is `template` itself, or the claim a replica of `workload` made from it. */
function belongs(claim: string, template: string, workload: string): boolean {
  if (claim === template) return true
  const made = `${template}-${workload}-`
  return claim.startsWith(made) && /^\d+$/.test(claim.slice(made.length))
}

/** What a mount is measured by: a StatefulSet's claim template, else the claim itself. */
export const measuredBy = (mount: Mount) => mount.claimName ?? claimOf(mount)

/** Whether `claim` holds data of `mount`: one claim, or one for each replica of a StatefulSet. */
export const claimBehind = (
  { kind, name }: Pick<Service, "kind" | "name">,
  mount: Mount,
  claim: string,
) => (kind === "StatefulSet" ? belongs(claim, measuredBy(mount), name) : claim === claimOf(mount))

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
