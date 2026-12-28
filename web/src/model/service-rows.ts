// The overview's services: the project's workloads and the databases operators run, counted
// together as the projects list and the sidebar count them.
import type { Database } from "@/model/databases"
import { reachableOutside } from "@/model/port-addresses"
import {
  domainsOf,
  endpointsOf,
  healthRank,
  isTask,
  restartsOf,
  serviceId,
  serviceTitle,
  statusOf,
  type Health,
  type Network,
  type Service,
} from "@/model/service"
import { storeTitle } from "@/model/rename"
import { measured, sumUsage, type Amount, type ProjectUsage } from "@/model/usage"

export type Row = { service: Service; database?: never } | { database: Database; service?: never }

export const rowsOf = (services: readonly Service[], databases: readonly Database[]): Row[] => [
  ...services.map((service) => ({ service })),
  ...databases.map((database) => ({ database })),
]

export const rowKey = ({ service, database }: Row) =>
  database ? `database:${database.kind}/${database.name}` : serviceId(service)

export const rowName = ({ service, database }: Row) =>
  database ? storeTitle(database) : serviceTitle(service)

const rowHealth = ({ service, database }: Row): Health =>
  database ? database.status.health : statusOf(service).health

export const rowUnhealthy = (row: Row) => rowHealth(row) === "fail" || rowHealth(row) === "warn"

export const rowHealthy = (row: Row) => rowHealth(row) === "ok" || rowHealth(row) === "idle"

export type RowType = "data" | "jobs" | "domain" | "internal"

/** The first type that fits, in the order of `RowType`. */
export function rowType(network: Network, { service, database }: Row): RowType {
  if (database || service.dataStore) return "data"
  if (isTask(service.kind)) return "jobs"
  return service.routeNames.length > 0 || endpointsOf(network, service).some(reachableOutside)
    ? "domain"
    : "internal"
}

/** The servers that its running replicas are on. */
export const rowServers = ({ service, database }: Row): string[] =>
  [
    ...new Set(
      (database ?? service).pods.flatMap(({ phase, node }) =>
        phase === "Running" && node ? [node] : [],
      ),
    ),
  ].toSorted()

export const rowRestarts = ({ service, database }: Row) => restartsOf(database ?? service)

/** What the running pods use together; nothing when none runs or one has no sample. */
export function rowUsage({ service, database }: Row, usage?: ProjectUsage): Amount | undefined {
  const pods = (database ?? service).pods.filter((pod) => pod.phase === "Running")
  const sum = sumUsage(measured({ pods }, usage))
  return sum.pods > 0 && sum.pods === pods.length ? sum : undefined
}

export type NumberSort = "restarts" | "cpu" | "memory"
export type RowSort = "name" | "status" | "server" | "domain" | NumberSort

export const isNumberSort = (sort: RowSort | undefined): sort is NumberSort =>
  sort === "restarts" || sort === "cpu" || sort === "memory"

/** Names, states and domains start from the first, numbers from the largest; `reversed` turns
 * that around. A row without the value comes last in both orders. */
export function sortRows(
  rows: readonly Row[],
  sort: RowSort,
  reversed: boolean,
  { network, usage }: { network: Network; usage?: ProjectUsage },
): Row[] {
  const valueOf = (row: Row) => {
    switch (sort) {
      case "name":
        return rowName(row)
      case "status":
        return healthRank[rowHealth(row)]
      case "server":
        return rowServers(row)[0]
      case "domain":
        return row.service && domainsOf(network, row.service)[0]?.host
      case "restarts":
        return rowRestarts(row)
      default:
        return rowUsage(row, usage)?.[sort]
    }
  }
  const direction = isNumberSort(sort) === reversed ? 1 : -1
  return rows
    .map((row) => ({ row, value: valueOf(row) }))
    .toSorted((a, b) => {
      const byName = rowName(a.row).localeCompare(rowName(b.row))
      if (a.value === undefined || b.value === undefined)
        return Number(a.value === undefined) - Number(b.value === undefined) || byName
      const order =
        typeof a.value === "string"
          ? a.value.localeCompare(String(b.value))
          : a.value - Number(b.value)
      return order * direction || byName
    })
    .map(({ row }) => row)
}

/** Rows listed before the button that shows the rest. */
const FIRST_ROWS = 20

/** How many of `rows` to list while folded: an unhealthy row is never left out. */
export const foldedLength = (rows: readonly Row[]) =>
  Math.min(rows.length, Math.max(FIRST_ROWS, rows.findLastIndex(rowUnhealthy) + 1))
