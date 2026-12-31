// A database's operator runs workloads and volumes of its own: CloudNativePG's instance pods and
// their claims, Percona's `<name>-rs0` StatefulSet and `mongod-data-…` claims. A workload whose
// controller chain ends at an owner the server names a database (its `engine`) belongs to that
// database; the project's pages show those as the database, not as services.
import type { Schemas } from "@/api/client"
import type { Edge } from "@/model/connections"
import { connected } from "@/model/connect"
import { engineName, type DatabaseSummary } from "@/model/databases"
import { ownerChain, ownerName, type Owner } from "@/model/owners"
import { serviceId, type Health, type Project, type Service } from "@/model/service"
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
  databases: DatabaseSummary[],
): DatabaseSummary | undefined {
  const owner = databaseOwner(service, owners)
  return owner && databases.find((d) => d.kind === owner.kind && d.name === ownerName(owner))
}

/** The workloads the database's operator runs for it. */
export const workloadsOf = (database: DatabaseSummary, project: Project) =>
  project.services.filter((s) => databaseOf(s, project.owners ?? [], [database]))

/** A database on the project map. */
export interface DatabaseNode {
  /** `database:<kind>/<name>`, `databaseKind`. */
  id: string
  database: DatabaseSummary
  health: Health
  /** Its members' volumes. */
  volumes: { name: string; size?: string | null }[]
}

const databaseNodeId = (
  database: Pick<DatabaseSummary, "engine" | "name" | "provider" | "unmanaged">,
) => `database:${databaseKind(database)}/${database.name}`

/** A database that names no size has that of its disk. */
export function databaseNodes(
  databases: DatabaseSummary[],
  disks: readonly Schemas.Disk[] = [],
): DatabaseNode[] {
  return databases.map((database) => ({
    id: databaseNodeId(database),
    database,
    health: database.status.health,
    volumes: database.claims.map((name) => ({
      name,
      size: database.storage ?? disks.find(({ claims }) => claims.includes(name))?.size,
    })),
  }))
}

/**
 * Edges to the databases: the connections the server found to a database's workloads, and each
 * service that reads the database's app user Secret. `project` is the whole project, before
 * its databases' workloads are taken out.
 */
export function databaseEdges(project: Project, databases: DatabaseSummary[]): Edge[] {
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
export function versionLabel(engine: DatabaseSummary["engine"], version?: string | null): string {
  if (!version) return ""
  const match = engine === "postgresql" ? /^(\d+)/.exec(version) : /^(\d+\.\d+)/.exec(version)
  return match?.[1] ?? version
}

/** `MongoDB 7.0`. */
export const engineVersion = (database: Pick<DatabaseSummary, "engine" | "version">) =>
  [engineName(database.engine), versionLabel(database.engine, database.version)]
    .filter(Boolean)
    .join(" ")
