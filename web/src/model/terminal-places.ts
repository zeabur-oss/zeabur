import type { Health, Pod, Project } from "@/model/service"
import { isTask, serviceId, serviceTitle, type Service } from "@/model/service"
import { withoutDatabases } from "@/model/database-parts"
import type { Database } from "@/model/databases"
import { databaseKind } from "@/lib/place"

/** A service or a database of the project, whose replicas a terminal can open in. */
export type TerminalPlace = {
  /** As `usePlace` names the page on screen. */
  id: string
  title: string
  health: Health
  pods: Pod[]
} & ({ service: Service; database?: undefined } | { database: Database; service?: undefined })

const databasePlace = (database: Pick<Database, "engine" | "provider" | "unmanaged" | "name">) =>
  `database:${databaseKind(database)}/${database.name}`

/** By name. A Job or CronJob is left out: its replicas end by themselves. */
export function terminalPlaces(
  project: Project | undefined,
  databases: Database[],
): TerminalPlace[] {
  const services = project ? withoutDatabases(project).services : []
  return [
    ...services
      .filter((service) => !isTask(service.kind))
      .map((service) => ({
        id: serviceId(service),
        title: serviceTitle(service),
        health: service.status.health,
        pods: service.pods,
        service,
      })),
    ...databases.map((database) => ({
      id: databasePlace(database),
      title: database.name,
      health: database.status.health,
      pods: database.pods,
      database,
    })),
  ].toSorted((a, b) => a.title.localeCompare(b.title))
}

/** The one on screen, else the first with a replica that runs. */
export const firstPlace = (
  places: TerminalPlace[],
  here: { service?: string; database?: string },
): TerminalPlace | undefined =>
  places.find((place) => place.id === here.service || place.id === `database:${here.database}`) ??
  places.find((place) => place.pods.some(podRuns)) ??
  places[0]

/** Whether a container of the pod runs now, so a terminal can open in it. */
export const podRuns = (pod: Pod): boolean =>
  pod.ready ||
  (pod.phase === "Running" &&
    (pod.containerStatuses ?? []).some((c) => !c.init && !c.waiting && !c.terminated))
