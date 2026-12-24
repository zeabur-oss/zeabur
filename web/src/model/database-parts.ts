// A database's operator runs workloads and volumes of its own: CloudNativePG's instance pods and
// their claims, Percona's `<name>-rs0` StatefulSet and `mongod-data-…` claims. A workload whose
// controller chain ends at an owner the server names a database (its `engine`) belongs to that
// database; the project's pages show those as the database, not as services.
import type { Edge } from "@/model/connections"
import { connected } from "@/model/connect"
import { engineName, type Database } from "@/model/databases"
import { ownerChain, ownerName, type Owner } from "@/model/owners"
import { serviceId, type Claim, type Health, type Project, type Service } from "@/model/service"
import { parseQuantity } from "@/lib/amount"
import { databaseKind } from "@/lib/place"

/** The database owner at the top of the service's controller chain. */
function databaseOwner(service: Service, owners: readonly Owner[]): Owner | undefined {
  const root = ownerChain(service, owners).at(-1)
  return root?.engine ? root : undefined
}

const key = (ref: { kind: string; name: string }) => `${ref.kind}/${ref.name}`

/** The project without its databases' own workloads, nor the connections to them. */
export function withoutDatabases(project: Project): Project {
  const owners = project.owners ?? []
  const parts = new Set(project.services.filter((s) => databaseOwner(s, owners)).map((s) => key(s)))
  if (parts.size === 0) return project
  return {
    ...project,
    services: project.services.filter((s) => !parts.has(key(s))),
    connections: project.connections.filter(
      (c) => !parts.has(key(c.from)) && !parts.has(key(c.to)),
    ),
  }
}

/** The database, among `databases`, whose workload this is. */
function databaseOf(
  service: Service,
  owners: readonly Owner[],
  databases: Database[],
): Database | undefined {
  const owner = databaseOwner(service, owners)
  return owner && databases.find((d) => d.kind === owner.kind && d.name === ownerName(owner))
}

/** The workloads the database's operator runs for it. */
export const workloadsOf = (database: Database, project: Project) =>
  project.services.filter((s) => databaseOf(s, project.owners ?? [], [database]))

/** A database on the project map. */
export interface DatabaseNode {
  /** `database:<kind>/<name>`, `databaseKind`. */
  id: string
  database: Database
  health: Health
  /** Its members' volumes. */
  volumes: { name: string; size?: string | null }[]
}

const databaseNodeId = (database: Pick<Database, "engine" | "name" | "provider" | "unmanaged">) =>
  `database:${databaseKind(database)}/${database.name}`

/** `claims` from the whole project give a volume its size when the database has none. */
export function databaseNodes(databases: Database[], claims: Claim[] = []): DatabaseNode[] {
  return databases.map((database) => ({
    id: databaseNodeId(database),
    database,
    health: database.status.health,
    volumes: database.claims.map((name) => ({
      name,
      size: database.storage ?? claims.find((c) => c.name === name)?.size,
    })),
  }))
}

/**
 * Edges to the databases: the connections the server found to a database's workloads, and each
 * service that reads the database's app user Secret. `project` is the whole project, before
 * its databases' workloads are taken out.
 */
export function databaseEdges(project: Project, databases: Database[]): Edge[] {
  const owners = project.owners ?? []
  const edges = new Map<string, Edge>()
  for (const connection of project.connections) {
    const part = project.services.find((s) => key(s) === key(connection.to))
    const database = part && databaseOf(part, owners, databases)
    const from = project.services.find((s) => key(s) === key(connection.from))
    if (!database || !from || databaseOwner(from, owners)) continue
    const id = `${serviceId(from)}->${databaseNodeId(database)}`
    edges.set(id, {
      id,
      from: serviceId(from),
      to: databaseNodeId(database),
      inferred: connection.inferred,
      evidence: connection.evidence,
    })
  }
  for (const database of databases) {
    const secret = database.app?.secretName
    if (!secret) continue
    for (const service of project.services) {
      if (databaseOwner(service, owners) || !connected(service, database)) continue
      const id = `${serviceId(service)}->${databaseNodeId(database)}`
      if (edges.has(id)) continue
      edges.set(id, {
        id,
        from: serviceId(service),
        to: databaseNodeId(database),
        inferred: false,
        evidence: [{ type: "sharedObject", object: { kind: "Secret", name: secret } }],
      })
    }
  }
  return [...edges.values()]
}

/** The version as the create form offers it: PostgreSQL's major, the others' major.minor. */
export function versionLabel(engine: Database["engine"], version?: string | null): string {
  if (!version) return ""
  const match = engine === "postgresql" ? /^(\d+)/.exec(version) : /^(\d+\.\d+)/.exec(version)
  return match?.[1] ?? version
}

/** `MongoDB 7.0`. */
export const engineVersion = (database: Pick<Database, "engine" | "version">) =>
  [engineName(database.engine), versionLabel(database.engine, database.version)]
    .filter(Boolean)
    .join(" ")

/** One row of the Storage card: a volume, or a database's volumes together. */
export interface StorageRow {
  key: string
  claims: Claim[]
  database?: Database
  /** Bytes asked for in all, when known. */
  bytes?: number
}

/** The services that mount it, without those of its own database. */
const usersOf = (claim: Claim, database: Database | undefined, owners: readonly Owner[]) =>
  database ? claim.services.filter((s) => !databaseOwner(s, owners)) : claim.services

/**
 * Volumes as Storage lists them. `claims` come from the whole project, so a database's volumes
 * still carry their size; a volume a database owns is one row with the database's others, and
 * its services are the ones outside the database (`owners` tells them apart). The volume of a
 * database that is not in `databases` keeps its workloads, so it does not look unused.
 */
export function storageRows(
  claims: Claim[],
  databases: Database[],
  owners: readonly Owner[] = [],
): StorageRow[] {
  const rows: StorageRow[] = []
  const byDatabase = new Map<string, StorageRow>()
  for (const claim of claims) {
    const database = databases.find((d) => d.claims.includes(claim.name))
    const services = usersOf(claim, database, owners)
    const own = { ...claim, services, orphan: claim.orphan && !database }
    const bytes =
      claim.sizeBytes ?? (database?.storage ? parseQuantity(database.storage) : undefined)
    if (!database || services.length > 0) {
      rows.push({
        key: claim.name,
        claims: [own],
        bytes: claim.sizeBytes ?? undefined,
      })
      continue
    }
    const id = databaseNodeId(database)
    const row = byDatabase.get(id)
    if (row) {
      row.claims.push(own)
      row.bytes = row.bytes === undefined || bytes === undefined ? undefined : row.bytes + bytes
    } else {
      const created: StorageRow = { key: id, claims: [own], database, bytes }
      byDatabase.set(id, created)
      rows.push(created)
    }
  }
  return rows
}

/** Whether nothing mounts it. */
export const isUnused = (row: StorageRow) =>
  !row.database && row.claims.every((claim) => claim.services.length === 0)

export function storageTotals(rows: readonly StorageRow[]) {
  const sizes = rows.flatMap((row) => (row.bytes === undefined ? [] : [row.bytes]))
  return {
    count: rows.reduce((sum, row) => sum + row.claims.length, 0),
    unused: rows.filter(isUnused).length,
    /** Bytes asked for by the volumes whose size is known; absent when none is. */
    bytes: sizes.length > 0 ? sizes.reduce((sum, size) => sum + size, 0) : undefined,
    /** The size of every volume is known. */
    complete: sizes.length === rows.length,
  }
}
