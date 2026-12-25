// The plans and forms that close a gap, from its typed fix. The server chooses the workload and
// the values; this only writes them as a change. The plan dialog shows it, and the person applies
// it or not.
import type { Schemas } from "@/api/client"
import type { PlanAsk } from "@/components/plan/planner"
import type { Translate } from "@/i18n"
import { databaseLink, serviceLink } from "@/lib/place"

type Gap = Schemas.Gap
type Project = Schemas.Project
type WorkloadRef = Schemas.WorkloadRef

/** The tool that manages the gap's service. The server refuses a plan that edits such a service,
 * because the tool would undo it. */
export const toolOf = ({ service }: Gap, project: Project) =>
  project.services.find((s) => s.id === service)?.provenance.tool ?? undefined

const editsService: readonly string[] = [
  "setResources",
  "addReadinessCheck",
] satisfies Gap["fix"]["type"][]

/** The plan that closes a gap, or `undefined` when a person must choose or act elsewhere. */
export function fixPlan(gap: Gap, project: Project, t: Translate): PlanAsk | undefined {
  const { fix } = gap
  if (editsService.includes(fix.type) && toolOf(gap, project)) return undefined
  switch (fix.type) {
    case "setResources": {
      const { container, requests, limits } = fix.values
      return {
        title: t("fix.resources", container),
        changes: [{ op: "resources", workload: fix.workload, container, requests, limits }],
      }
    }
    case "addReadinessCheck": {
      if (!fix.values) return undefined
      const { container, port, periodSeconds } = fix.values
      return {
        title: t("fix.readiness", container),
        changes: [
          {
            op: "probe",
            workload: fix.workload,
            container,
            probe: "readiness",
            set: { handler: "TCPSocket", port, periodSeconds },
          },
        ],
      }
    }
    case "allowConnection": {
      const from = project.services.find((s) => s.id === fix.from)
      const to = project.services.find((s) => s.id === fix.to)
      if (!from || !to) return undefined
      return {
        title: t("reach.planAllowFrom", from.name, to.name),
        changes: [{ op: "create", object: fix.policy }],
        service: fix.workload,
      }
    }
    case "createPolicies":
      return {
        title: t("fix.isolateProject", project.namespace),
        changes: fix.policies.map((object) => ({ op: "create", object })),
      }
    case "warnRestricted":
      return {
        title: t("fix.warnRestricted", project.namespace),
        changes: [{ op: "warnRestricted" }],
      }
    default:
      return undefined
  }
}

type FixLink =
  | ReturnType<typeof serviceLink>
  | ReturnType<typeof databaseLink>
  | { to: "/cluster/backups" }
  | { to: "/projects/$project/create/$what"; params: { project: string; what: string } }

export type FixForm = {
  link: FixLink
  label: "gap.setUpBackups" | "gap.openSettings" | "gap.createDatabase"
}

/** The form that asks for what a fix needs and ends in a plan. */
export function fixLink({ fix }: Gap, project: Project): FixForm | undefined {
  const page = (
    workload: WorkloadRef | null | undefined,
    tab: "compute" | "health-checks" | "storage",
    label: FixForm["label"] = "gap.openSettings",
  ) => (workload ? { link: serviceLink(project.namespace, workload, { tab }), label } : undefined)
  switch (fix.type) {
    case "setResources":
      return page(fix.workload, "compute")
    case "addReadinessCheck":
      return page(fix.workload, "health-checks")
    case "seeVolumeHealth":
      return page(fix.workload, "storage")
    case "backUpDatabase":
      return {
        link: databaseLink(
          project.namespace,
          { engine: "postgresql", name: fix.database },
          "backups",
        ),
        label: "gap.setUpBackups",
      }
    case "backUpVolume":
      return page(fix.workload, "storage", "gap.setUpBackups")
    case "createDatabase":
      return {
        link: {
          to: "/projects/$project/create/$what",
          params: { project: project.namespace, what: fix.engine },
        },
        label: "gap.createDatabase",
      }
    case "backUpCluster":
      return { link: { to: "/cluster/backups" }, label: "gap.setUpBackups" }
    default:
      return undefined
  }
}

/** A gap's fix: its plan, or else the form that ends in one. */
export function fixOf(
  gap: Gap,
  project: Project | undefined,
  t: Translate,
): { ask?: PlanAsk; form?: FixForm } {
  if (!project) return {}
  const ask = fixPlan(gap, project, t)
  return ask ? { ask } : { form: fixLink(gap, project) }
}
