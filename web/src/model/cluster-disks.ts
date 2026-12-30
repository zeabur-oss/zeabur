// The disks of the whole cluster as the server found them: whose each is, and whether a Pod mounts
// it. Which place and how much room to say is up to the page, as for a project's disks.
import type { Schemas } from "@/api/client"
import { placeOf, sharesServer, uidOf, type Disk } from "@/model/disk"
import { diskOrder, type DiskService, type ListedDisk } from "@/model/project-disks"
import { classNamed } from "@/model/storage"
import { databaseFill } from "@/model/volume-use"

export type ClusterDisk = ListedDisk & {
  project: string
  /** The project as a person knows it; absent for a component's disk. */
  title?: string
  /** Not in a project: listed, with no action. */
  component: boolean
}

export const clusterDisks = (
  rows: readonly Schemas.ClusterDisk[],
  classes: Schemas.StorageClassView[],
): ClusterDisk[] =>
  rows
    .map((row) => clusterDisk(row, classes))
    .toSorted((a, b) => Number(a.component) - Number(b.component) || diskOrder(a, b))

function diskOf(row: Schemas.ClusterDisk, classes: Schemas.StorageClassView[]): Disk {
  const { claims, storage } = row
  const storageClass = classNamed({ classes: { items: classes } }, row.storageClass)
  return {
    claims,
    uid: uidOf(storage),
    storageClass,
    unlimited: sharesServer(storage, storageClass),
    size: row.size ?? undefined,
    fill: databaseFill(row.usage, claims),
    place: placeOf(storage, storageClass, row.node ?? undefined),
  }
}

function clusterDisk(row: Schemas.ClusterDisk, classes: Schemas.StorageClassView[]): ClusterDisk {
  const { claims, usedBy } = row
  const common = {
    key: claims.join(),
    project: row.namespace,
    title: row.title ?? undefined,
    component: !row.project,
    disk: diskOf(row, classes),
  }
  switch (usedBy.type) {
    case "service": {
      const users = usedBy.users.map(userOf)
      // Two StatefulSets without claims yet can have templates of the same name.
      const key = `${users[0]?.kind}/${users[0]?.name}/${common.key}`
      return { ...common, key, kind: "service", users, mount: { mountPath: usedBy.mountPath } }
    }
    case "database":
      return { ...common, kind: "database", database: usedBy }
    default:
      return { ...common, kind: "other", ...podUse(row) }
  }
}

/** Whether a Pod mounts a disk with no known user. Who uses a component's disk is not looked up,
 * so nothing is said of it. */
function podUse({ project, storage }: Schemas.ClusterDisk) {
  const [stored] = project ? storage : []
  return { mounted: stored?.mounted ?? undefined, unusedSince: stored?.unusedSince ?? undefined }
}

/** The list does not say what a service is for, so its icon is that of its kind. */
const userOf = (user: Schemas.DiskUser): DiskService => ({
  ...user,
  role: user.kind === "Job" || user.kind === "CronJob" ? "job" : "worker",
})

/** The disk among those of its project, read whole, that `listed` is. */
export const sameDisk = <D extends ListedDisk>(disks: readonly D[], listed: ListedDisk) =>
  disks.find(
    (d) =>
      d.disk.claims.some((claim) => listed.disk.claims.includes(claim)) &&
      (d.kind !== "service" ||
        listed.kind !== "service" ||
        d.users.some((u) => listed.users.some((l) => l.kind === u.kind && l.name === u.name))),
  )
