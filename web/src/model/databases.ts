// Databases an operator runs: the objects Zeabur's forms create, and what the pages show of them.
//
// PostgreSQL is a CloudNativePG `Cluster`, created from Zeabur Catalog's `postgresql` template; its
// image follows the CloudNativePG component's image catalog. Its backups go through the Barman Cloud plugin (an
// `ObjectStore` with the S3 target, named in the cluster's `spec.plugins`, and `ScheduledBackup` /
// `Backup` objects with `method: plugin`). The in-tree `barmanObjectStore` is deprecated and gone in
// CloudNativePG 1.32.
// https://cloudnative-pg.io/plugin-barman-cloud/docs/usage/
//
// MongoDB is a `PerconaServerMongoDB` replica set without sharding; its backups are Percona Backup
// for MongoDB, configured in `spec.backup` (a storage and scheduled tasks), and an on-demand backup
// is a `PerconaServerMongoDBBackup`.
// https://docs.percona.com/percona-operator-for-mongodb/backups.html
//
// MySQL is a MOCO `MySQLCluster`; its backups are a `BackupPolicy` the cluster names, which MOCO
// runs as a CronJob into `s3://<bucket>/moco/<namespace>/<name>`.
// https://cybozu-go.github.io/moco/backup.html
//
// MariaDB is a mariadb-operator `MariaDB`; its backups are `Backup` objects, scheduled or not.
// https://github.com/mariadb-operator/mariadb-operator/blob/main/docs/logical_backup.md
//
// Dragonfly is a Dragonfly Operator `Dragonfly`; it snapshots to its volume. It loads the same
// snapshots when it starts, so they are not a separate copy, and Zeabur offers no backups for it.
// https://www.dragonflydb.io/docs/managing-dragonfly/backups
import type { Schemas } from "@/api/client"
import type { ObjectAddress } from "@/api/queries/objects"
import type { Ref } from "@/lib/objects"
import { asRegarding } from "@/model/service"
import { joinWords } from "@/lib/shell-words"

/** A database as the project's document has it. */
export type DatabaseSummary = Omit<Schemas.DatabaseSummary, "readers">
/** A database with its backups, its restore and its settings. */
export type Database = Schemas.Database
export type Engine = Schemas.DatabaseEngine
type Change = Schemas.Change

export const engines: Engine[] = ["postgresql", "mongodb", "mysql", "mariadb", "dragonfly"]

const ENGINE_NAMES: Record<Engine, string> = {
  postgresql: "PostgreSQL",
  mongodb: "MongoDB",
  mysql: "MySQL",
  mariadb: "MariaDB",
  dragonfly: "Dragonfly",
}

export const engineName = (engine: Engine) => ENGINE_NAMES[engine]

/** The provider of MongoDB Controllers for Kubernetes, whose databases Zeabur does not create. */
const MCK = "mongodb-kubernetes"

/** The operator's name where the engine's alone would be ambiguous. */
export const operatorName = (operator: Pick<Schemas.DatabaseOperator, "module" | "engine">) =>
  operator.module === MCK ? "MongoDB Controllers for Kubernetes" : engineName(operator.engine)

/** The operators that gave no answer, so their databases may be missing. A refusal is an answer. */
export const unanswered = (
  read: Pick<Schemas.DatabaseList, "operators"> | undefined,
): Schemas.DatabaseOperator[] =>
  read?.operators.filter(({ error }) => error && error.code >= 500) ?? []

/** The server's licence, when it is not an open-source one. */
export const engineLicence: Partial<Record<Engine, string>> = {
  dragonfly: "Apache-2.0 AND BUSL-1.1",
}

/** Member counts the form offers. A MongoDB replica set and a MOCO cluster vote, so their counts
 * are odd. */
export const memberChoices: Record<Engine, number[]> = {
  postgresql: [1, 2, 3, 4, 5],
  mongodb: [1, 3, 5],
  mysql: [1, 3, 5],
  mariadb: [1, 2, 3],
  dragonfly: [1, 2, 3],
}

/** The operators Zeabur creates databases with: not those whose databases it
 * does not create. */
export const creatable = (operators: Schemas.DatabaseOperator[]) =>
  operators.filter((o) => !o.unmanaged)

/** The key of the database name for the word of `status`; a word a database never gets reads as unknown. */
export const dbWord = (status: Schemas.ServiceStatus) => {
  switch (status.word) {
    case "ready":
    case "degraded":
    case "failed":
    case "paused":
      return `db.state.${status.word}` as const
    case "rollingOut":
      return "status.rollingOut" as const
    default:
      return "db.state.unknown" as const
  }
}

export const SCHEMES: Record<Engine, string> = {
  postgresql: "postgresql",
  mongodb: "mongodb",
  mysql: "mysql",
  mariadb: "mysql",
  dragonfly: "redis",
}

/** Where the database's own object lives in the objects API: a custom resource of its operator. */
export function databaseAddress(database: Database): ObjectAddress {
  return {
    group: database.apiGroup,
    version: database.apiGroupVersion,
    resource: database.resource,
    name: database.name,
  }
}

export const databaseRef = ({ apiGroup, kind, name }: DatabaseSummary): Ref => ({
  group: apiGroup,
  kind,
  name,
})

/** What the events of a database are about: its object, its members and their volumes. */
export const databaseEventObjects = (database: Database): string[] => [
  `${database.kind}/${database.name}`,
  ...asRegarding("Pod", database.pods),
  ...database.claims.map((claim) => `PersistentVolumeClaim/${claim}`),
]

/** kubectl commands for the tools terminal: the object, and a shell in the database. */
export function commands(project: string, database: Database) {
  const ns = joinWords([project])
  const name = joinWords([database.name])
  const resource = `${database.resource}.${databaseAddress(database).group}`
  const describe = `kubectl get ${resource} ${name} -n ${ns} -o wide`
  if (!database.shell) return { describe }
  const { pod, container, command } = database.shell
  const target = `${joinWords([pod])} -c ${joinWords([container])}`
  return { describe, shell: `kubectl exec -it -n ${ns} ${target} -- ${joinWords(command)}` }
}

/** Deleting the database: its object, with what it owns and what Zeabur made for it, which the
 * plan lists. Backups already in object storage stay. */
export function deleteDatabase(database: Database): Change[] {
  const { group, version, resource } = databaseAddress(database)
  return [
    {
      op: "delete",
      resource: { group, version, resource },
      name: database.name,
      uid: database.origin.uid,
      owned: true,
    },
  ]
}

/** Restarting the database: the operator replaces its instances. */
export function restartDatabase(database: Database): Change[] {
  const { group, version, resource } = databaseAddress(database)
  return [{ op: "restartRoot", resource: { group, version, resource }, name: database.name }]
}
