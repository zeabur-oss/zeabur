// Where a gap is closed, from its typed fix: the form that asks for what the fix needs. Nothing is
// filled in there.
import type { Schemas } from "@/api/client"
import { databaseLink, serviceLink } from "@/lib/place"

type Gap = Schemas.Gap
type WorkloadRef = Schemas.WorkloadRef

type FixLink =
  | ReturnType<typeof serviceLink>
  | ReturnType<typeof databaseLink>
  | { to: "/cluster/backups" }
  | { to: "/projects/$project/settings"; params: { project: string }; hash: "connections" }

export type FixForm = {
  link: FixLink
  label: "gap.setUpBackups" | "gap.openSettings"
}

/** The setting of `project` that says who can connect to it. */
export const connectionsForm = (project: string): FixForm => ({
  link: { to: "/projects/$project/settings", params: { project }, hash: "connections" },
  label: "gap.openSettings",
})

/** The form for a fix, or `undefined` when a person must choose or act elsewhere. */
export function fixForm({ fix }: Gap, project: string): FixForm | undefined {
  const page = (
    workload: WorkloadRef | null | undefined,
    tab: "networking" | "storage",
    label: FixForm["label"] = "gap.openSettings",
  ) => (workload ? { link: serviceLink(project, workload, { tab }), label } : undefined)
  switch (fix.type) {
    case "limitConnections":
      return connectionsForm(project)
    case "allowConnection":
      return page(fix.workload, "networking")
    case "seeVolumeHealth":
      return page(fix.workload, "storage")
    case "backUpDatabase":
      return {
        link: databaseLink(project, { engine: "postgresql", name: fix.database }, "backups"),
        label: "gap.setUpBackups",
      }
    case "backUpVolume":
      return page(fix.workload, "storage", "gap.setUpBackups")
    case "backUpCluster":
      return { link: { to: "/cluster/backups" }, label: "gap.setUpBackups" }
    default:
      return undefined
  }
}
