// The disks of the whole cluster: those of a project, with the project each is in.
import type { Schemas } from "@/api/client"
import { diskOrder, listedDisk, type ListedDisk } from "@/model/project-disks"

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

function clusterDisk(row: Schemas.ClusterDisk, classes: Schemas.StorageClassView[]): ClusterDisk {
  const storage = { classes: { items: classes }, claims: { items: row.storage } }
  const listed = listedDisk(row, storage, row.usage)
  const component = !row.project
  // Who uses a component's disk is not looked up, so nothing is said of its Pods.
  const shown = component && listed.kind === "other" ? { ...listed, mounted: undefined } : listed
  return { ...shown, project: row.namespace, title: row.title ?? undefined, component }
}
