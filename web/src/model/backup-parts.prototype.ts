// PROTOTYPE (branch proto/objects-page, VITE_PROTO_BACKUPS=1): backup runs belong to what they
// back up, not to the services list. A chain that ends at a Backup labelled
// `zeabur.com/database` is that database's; one that ends at a K8up Schedule is the volume's,
// shown under the services that mount it, as the backups API's coverage says.
import { ownerChain, ownerName, type Owner } from "@/model/owners"
import type { Schemas } from "@/api/client"
import { serviceId, type Project, type Service } from "@/model/service"

export const backupsPrototype = import.meta.env.VITE_PROTO_BACKUPS === "1"

export interface VolumeBackup {
  claim: string
  schedule: Owner
  /** The newest backup or prune run failed. */
  failed: ("backup" | "prune")[]
}

const key = (ref: { kind: string; name: string }) => `${ref.kind}/${ref.name}`

function partOf(service: Service, owners: readonly Owner[]) {
  const top = ownerChain(service, owners).at(-1)
  if (!top) return undefined
  if (top.kind === "Backup" && top.metadata.labels?.["zeabur.com/database"]) return { top }
  if (top.kind === "Schedule" && top.apiVersion.startsWith("k8up.io/")) return { top, schedule: top }
  return undefined
}

/** The project without backup runs, and each service's volume backups. */
export function withoutBackups(
  project: Project,
  backups?: Schemas.ProjectBackups,
): {
  project: Project
  volumeBackups: Map<string, VolumeBackup[]>
} {
  const owners = project.owners ?? []
  const parts = new Set<string>()
  const schedules = new Map<string, Owner>()
  const newestPrune = new Map<string, Service>()
  for (const service of project.services) {
    const part = partOf(service, owners)
    if (!part) continue
    parts.add(key(service))
    if (!part.schedule) continue
    const name = ownerName(part.schedule)
    schedules.set(name, part.schedule)
    const prune = ownerChain(service, owners).some((o) => o.kind === "Prune")
    const newest = newestPrune.get(name)
    if (prune && (!newest || (service.createdAt ?? "") > (newest.createdAt ?? "")))
      newestPrune.set(name, service)
  }
  const volumeBackups = new Map<string, VolumeBackup[]>()
  const services = project.services.filter((s) => !parts.has(key(s)))
  for (const service of services)
    for (const container of service.containers ?? [])
      for (const mount of container.mounts ?? []) {
        const coverage = backups?.coverage.find(
          (c) => c.target.kind === "volume" && c.target.name === mount.claimName,
        )
        const by = coverage?.scheduledBy.find((s) => s.startsWith("k8up:"))
        const schedule = by && schedules.get(by.split("/").pop() ?? "")
        if (!schedule) continue
        const failed: VolumeBackup["failed"] = []
        if (coverage?.lastRun?.outcome === "failed") failed.push("backup")
        if (newestPrune.get(ownerName(schedule))?.status?.health === "fail") failed.push("prune")
        const id = serviceId(service)
        const list = volumeBackups.get(id) ?? []
        if (!list.some((b) => b.claim === mount.claimName))
          volumeBackups.set(id, [...list, { claim: mount.claimName!, schedule, failed }])
      }
  return {
    project: {
      ...project,
      services,
      connections: project.connections.filter(
        (c) => !parts.has(key(c.from)) && !parts.has(key(c.to)),
      ),
    },
    volumeBackups,
  }
}
