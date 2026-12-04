// The overview's services: the project's workloads and the databases operators run, counted
// together as the projects list and the sidebar count them.
import type { Schemas } from "@/api/client"
import { stateHealth, type Database } from "@/model/databases"
import {
  healthRank,
  replicaCounts,
  restartsOf,
  serviceId,
  statusOf,
  type Health,
  type Service,
} from "@/model/service"

export type Row = { service: Service; database?: never } | { database: Database; service?: never }

export const rowsOf = (services: readonly Service[], databases: readonly Database[]): Row[] => [
  ...services.map((service) => ({ service })),
  ...databases.map((database) => ({ database })),
]

export const rowKey = ({ service, database }: Row) =>
  database ? `database:${database.kind}/${database.name}` : serviceId(service)

export const rowName = ({ service, database }: Row) => (database ? database.name : service.name)

export const rowKind = ({ service, database }: Row) => (database ? database.kind : service.kind)

export const rowHealth = ({ service, database }: Row): Health =>
  database ? stateHealth[database.state] : statusOf(service).health

export const rowNeedsAttention = (row: Row) =>
  rowHealth(row) === "fail" || rowHealth(row) === "warn"

export const rowHealthy = (row: Row) => rowHealth(row) === "ok" || rowHealth(row) === "idle"

export const rowRestarts = ({ service, database }: Row) => restartsOf(database ?? service)

/** Ready over desired; 2 for a row that wants none, so it sorts after the full ones. */
const readyRatio = ({ service, database }: Row) => {
  const { ready, desired } = database
    ? { ready: database.ready, desired: database.members }
    : replicaCounts(service)
  return desired > 0 ? ready / desired : 2
}

export type RowSort = "name" | "status" | "ready" | "restarts" | "kind"

export function compareRows(key: RowSort, a: Row, b: Row): number {
  switch (key) {
    case "status":
      return healthRank[rowHealth(a)] - healthRank[rowHealth(b)]
    case "ready":
      return readyRatio(a) - readyRatio(b)
    case "restarts":
      return rowRestarts(a) - rowRestarts(b)
    case "kind":
      return rowKind(a).localeCompare(rowKind(b))
    default:
      return rowName(a).localeCompare(rowName(b))
  }
}

/** The project's health counts with its databases counted as services, as the projects list
 * counts them. */
export function healthWithDatabases(
  health: Schemas.ProjectHealth,
  databases: readonly Database[],
): Schemas.ProjectHealth {
  const out = { ...health }
  for (const database of databases) {
    out.services += 1
    const each = stateHealth[database.state]
    if (each === "fail") out.failing += 1
    else if (each === "warn") out.warning += 1
    else if (each === "progress") out.progressing += 1
    else out.healthy += 1
  }
  out.worst =
    out.failing > 0 ? "fail" : out.warning > 0 ? "warn" : out.progressing > 0 ? "progress" : "ok"
  return out
}
