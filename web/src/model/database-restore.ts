// Restoring a backup into a new database, and moving services between the two. The new database
// copies the original's spec and starts from the backup; the original is not changed. The
// `zeabur.com/restored-*` annotations tie the two together for the pages.
import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { databaseOfEnv, type Target } from "@/model/connect"
import {
  APP_DATABASE,
  APP_SECRET,
  backupEngine,
  jobAccount,
  MOCO_JOB_RESOURCES,
  madeFor,
  passwordSecret,
  perThreadCaches,
  splitDestination,
  type Database,
} from "@/model/databases"
import type { TimeRange } from "@/model/restore-form"

type Change = Schemas.Change
type EnvEdit = Schemas.EnvEdit
type Manifest = Record<string, unknown>

/** A backup a new database can start from. */
export interface RestorePoint {
  /** The run's name. */
  backup: string
  /** When the backup started, if known: writes after it may not be in it. */
  time?: string
  /** What the operator restores: CloudNativePG's backup ID, Percona's destination, a time. */
  from?: string
  /** A point in time to recover to, RFC 3339 in UTC, instead of a backup (CloudNativePG). */
  target?: string
}

/** The times between which any one can be restored, for a database that archives its log. */
export function recoveryRange(database: Database): TimeRange | undefined {
  const { anyTimeFrom, restorableTo } = database.backups.standing
  if (!anyTimeFrom || !restorableTo) return undefined
  return { from: new Date(anyTimeFrom), to: new Date(restorableTo) }
}

/** A time as RFC 3339 in UTC, to the second. */
const utcInstant = (time: Date) => time.toISOString().replace(/\.\d{3}Z$/, "Z")

/** `time` as an `<input type="datetime-local">` value, to the second, in UTC or the viewer's zone. */
export function inputTime(time: Date, utc: boolean): string {
  const shown = utc ? time : new Date(time.getTime() - time.getTimezoneOffset() * 60_000)
  return shown.toISOString().slice(0, 19)
}

/** The time an `inputTime` value says; none while it is not one. */
export function timeOfInput(text: string, utc: boolean): Date | undefined {
  const time = new Date(utc ? `${text}Z` : text)
  return Number.isNaN(time.getTime()) ? undefined : time
}

/** A point in time as a restore point. */
export const pointInTime = (time: Date): RestorePoint => {
  const target = utcInstant(time)
  return { backup: target, time: target, target }
}

/** The backups a database can be restored from, newest first. */
export function restorePoints(database: Database): RestorePoint[] {
  if (!database.backups.standing.restorableTo) return []
  return database.backups.runs
    .filter((r) => r.outcome === "succeeded" && r.restoreFrom)
    .map((r) => ({
      backup: r.name,
      time: r.startedAt ?? undefined,
      from: r.restoreFrom ?? undefined,
    }))
}

/** `<name>-restored-<MMDD>`, the original's name cut to fit `max`. */
export function restoredName(
  name: string,
  now: Date,
  max: number = rules.DatabaseName.maxLength,
): string {
  const suffix = `-restored-${String(now.getMonth() + 1).padStart(2, "0")}${String(now.getDate()).padStart(2, "0")}`
  return `${name.slice(0, max - suffix.length).replace(/-+$/, "")}${suffix}`
}

const PLUGIN = "barman-cloud.cloudnative-pg.io"
type Spec = Manifest
type Store = NonNullable<Database["backups"]["store"]>

const create = (body: Schemas.KubeObject): Change => ({ op: "create", object: { ...body } })

/** What one engine adds to the copy: it edits `spec` in place and returns the writes. */
interface Restoring {
  source: Database
  point: RestorePoint
  name: string
  project: string
  spec: Spec
  store?: Store
  /** The copy's object, once `spec` is set. */
  object: Schemas.KubeObject
  /** A new Secret with a password Zeabur makes at apply, key `password`. */
  secret: (name: string) => Change
  /** The values of the original's Secret that `keptSecret` names, for the copy's own. */
  copied?: Record<string, string>
}

const secretOf = (name: string, data: Record<string, string>): Change =>
  create({ apiVersion: "v1", kind: "Secret", metadata: { name }, type: "Opaque", stringData: data })

/** The original's Secret whose passwords the backup holds, and the suffix of the copy's own:
 * MongoDB's system users, MySQL's app user, MariaDB's root. The copy gets a Secret of its own with
 * the same values, so it still starts when the original and its Secrets are deleted. */
export function keptSecret(source: Database): { name: string; suffix: string } | undefined {
  const object = source.object as { metadata?: Manifest; spec?: Manifest } | undefined
  const spec = object?.spec ?? {}
  if (source.engine === "mongodb") {
    const users = (spec.secrets as { users?: string } | undefined)?.users
    return { name: users ?? "percona-server-mongodb-users", suffix: "secrets" }
  }
  if (source.engine === "mysql") {
    const app = (object?.metadata?.annotations as Record<string, string> | undefined)?.[APP_SECRET]
    return app ? { name: app, suffix: "app" } : undefined
  }
  if (source.engine === "mariadb") {
    const root = (spec.rootPasswordSecretKeyRef as { name?: string } | undefined)?.name
    return root ? { name: root, suffix: "root" } : undefined
  }
  return undefined
}

/** A database made from the catalog owns its workload account, so the copy needs its own once the
 * original is deleted. `runners` name the account; a custom one stays. */
function ownAccount(runners: Manifest[], source: string, copy: string): Change[] {
  const owned = runners.filter((r) => r.serviceAccountName === `${source}-workload`)
  if (owned.length === 0) return []
  for (const runner of owned) runner.serviceAccountName = `${copy}-workload`
  return [
    create({
      apiVersion: "v1",
      kind: "ServiceAccount",
      metadata: { name: `${copy}-workload` },
      automountServiceAccountToken: false,
    }),
  ]
}

/** Where the original archives: its object store and the server name its backups are under,
 * its own name unless set. */
function archiveOf(spec: Spec, source: Database, store?: Store) {
  const plugins = Array.isArray(spec.plugins) ? (spec.plugins as Manifest[]) : []
  const parameters = (plugins.find((p) => p.name === PLUGIN)?.parameters ?? {}) as Manifest
  return {
    barmanObjectName: parameters.barmanObjectName ?? store?.name,
    serverName: parameters.serverName ?? source.name,
  }
}

const recoveryTarget = (point: RestorePoint) =>
  point.target ? { targetTime: point.target } : { backupID: point.from, targetImmediate: true }

function restorePostgresql({ source, point, spec, store, object }: Restoring): Change[] {
  const archive = archiveOf(spec, source, store)
  delete spec.plugins
  spec.bootstrap = {
    recovery: {
      source: source.name,
      database: source.app?.database ?? source.connection.database ?? "app",
      owner: source.app?.username ?? "app",
      recoveryTarget: recoveryTarget(point),
    },
  }
  spec.externalClusters = [{ name: source.name, plugin: { name: PLUGIN, parameters: archive } }]
  return [create(object)]
}

/** Where the original's backups go, as Percona's restore reads them. */
function backupS3(backup: Manifest, store?: Store) {
  const storages = (backup.storages as Record<string, Manifest> | undefined) ?? {}
  return storages[store?.name ?? "backups"]?.s3
}

// A logical dump holds the system users, so the copy's users Secret has the original's values.
// Percona runs a restore through the backup agent, so the copy has backups on even when the
// original has them off, without scheduled tasks.
function restoreMongodb({ source, point, name, spec, store, object, copied }: Restoring): Change[] {
  const backup = (spec.backup as Manifest | undefined) ?? {}
  const s3 = backupS3(backup, store)
  spec.backup = { ...backup, enabled: true, tasks: [] }
  const users = copied ? `${name}-secrets` : keptSecret(source)?.name
  spec.secrets = { ...(spec.secrets as Manifest | undefined), users }
  perThreadCaches(spec, source.version)
  const own = copied ? [secretOf(`${name}-secrets`, copied)] : []
  own.push(...ownAccount((spec.replsets as Manifest[] | undefined) ?? [], source.name, name))
  return [
    ...own,
    create(object),
    create({
      apiVersion: "psmdb.percona.com/v1",
      kind: "PerconaServerMongoDBRestore",
      metadata: { name: `${name}-restore` },
      spec: { clusterName: name, backupSource: { type: "logical", destination: point.from, s3 } },
    }),
  ]
}

function restoreMysql({ source, point, name, project, spec, store, object, copied }: Restoring) {
  delete spec.backupPolicyName
  delete spec.offline
  const { bucket } = splitDestination(store?.destination)
  const endpoint = store?.endpoint ? { endpointURL: store.endpoint } : {}
  const storageClass = source.storageClass ? { storageClassName: source.storageClass } : {}
  const account = `${name}-restore`
  spec.restore = {
    sourceName: source.name,
    sourceNamespace: project,
    restorePoint: point.from,
    jobConfig: {
      serviceAccountName: account,
      bucketConfig: { bucketName: bucket, ...endpoint, usePathStyle: true },
      envFrom: [{ secretRef: { name: store?.secretName ?? `${source.name}-backups-s3` } }],
      ...MOCO_JOB_RESOURCES,
      workVolume: {
        ephemeral: {
          volumeClaimTemplate: {
            spec: {
              accessModes: ["ReadWriteOnce"],
              ...storageClass,
              resources: { requests: { storage: source.storage ?? "10Gi" } },
            },
          },
        },
      },
    },
  }
  if (!copied) return [jobAccount(account), create(object)]
  object.metadata.annotations = { ...object.metadata.annotations, [APP_SECRET]: `${name}-app` }
  return [jobAccount(account), secretOf(`${name}-app`, copied), create(object)]
}

// The dump holds the original's root password: the copy's root Secret has the same values.
function restoreMariadb({ source, point, name, spec, store, object, secret, copied }: Restoring) {
  delete spec.suspend
  const root = (spec.rootPasswordSecretKeyRef as Manifest | undefined) ?? {}
  const kept = copied ? [secretOf(`${name}-root`, copied)] : []
  kept.push(...ownAccount([spec], source.name, name))
  if (copied) spec.rootPasswordSecretKeyRef = { ...root, name: `${name}-root`, generate: false }
  spec.bootstrapFrom = {
    backupRef: { name: store?.name },
    ...(point.from ? { targetRecoveryTime: point.from } : {}),
  }
  if (!spec.passwordSecretKeyRef) return [...kept, create(object)]
  spec.passwordSecretKeyRef = { name: `${name}-app`, key: "password", generate: false }
  return [...kept, secret(`${name}-app`), create(object)]
}

const RESTORE = {
  postgresql: restorePostgresql,
  mongodb: restoreMongodb,
  mysql: restoreMysql,
  mariadb: restoreMariadb,
}

/** The copy's metadata: its name, the original's finalizers, and where it came from. MOCO's
 * app user is in the dump, so the copy names a Secret with the same password. */
function copyMetadata(
  original: Manifest | undefined,
  source: string,
  point: RestorePoint,
  name: string,
) {
  const annotations = (original?.annotations as Record<string, string> | undefined) ?? {}
  const kept = Object.entries(annotations).filter(
    ([key]) => key === APP_DATABASE || key === APP_SECRET,
  )
  return {
    name,
    ...(original?.finalizers ? { finalizers: original.finalizers } : {}),
    annotations: {
      ...Object.fromEntries(kept),
      "zeabur.com/restored-from": source,
      "zeabur.com/restored-backup": point.backup,
      ...(point.time ? { "zeabur.com/restored-time": point.time } : {}),
    },
  }
}

/** The writes that make `name` from `point` of `source`: a copy of its object that starts from
 * the backup, Percona's restore, a password of its own where Zeabur keeps one, and a copy of the
 * Secret `keptSecret` names when its values (`copied`) are given. */
export function restoreChanges(
  source: Database,
  point: RestorePoint,
  name: string,
  project: string,
  copied?: Record<string, string>,
): Change[] {
  const original = source.object as Manifest & { metadata?: Manifest; spec?: Manifest }
  const spec = structuredClone(original.spec ?? {})
  const object = {
    apiVersion: source.apiVersion,
    kind: source.kind,
    metadata: copyMetadata(original.metadata, source.name, point, name),
    spec,
  }
  return madeFor(
    name,
    RESTORE[backupEngine(source)]({
      source,
      point,
      name,
      project,
      spec,
      store: source.backups.store ?? undefined,
      object,
      secret: passwordSecret,
      copied,
    }),
  )
}

/** The database `database` was restored from, and the ones restored from it. */
export function restoreKin(database: Database, all: Database[]) {
  const same = all.filter((d) => d.engine === database.engine && d.name !== database.name)
  return {
    source: database.restored ? same.find((d) => d.name === database.restored?.from) : undefined,
    copies: same.filter((d) => d.restored?.from === database.name),
  }
}

type Repoint = Pick<Database, "engine" | "name" | "connection" | "app">

type Env = Target["containers"][number]["env"][number]

/** The Secret of `to` that matches the one of `from` that `secret` names. */
function matchingSecret(secret: string, from: Repoint, to: Repoint) {
  if (secret === from.app?.secretName) return to.app?.secretName
  if (secret === from.connection.secretName) return to.connection.secretName
  return undefined
}

/** The edit that makes one variable read `to` instead of `from`, if it needs one. */
function repoint(env: Env, from: Repoint, to: Repoint): EnvEdit | undefined {
  const at = `@${from.connection.host}:`
  if (env.source.kind === "Secret") {
    const name = env.source.name ? matchingSecret(env.source.name, from, to) : undefined
    if (!name || name === env.source.name) return undefined
    return { op: "set", name: env.name, valueFrom: { secretName: name, key: env.source.key } }
  }
  if (env.source.kind !== "Literal" || !env.value?.includes(at)) return undefined
  return { op: "set", name: env.name, value: env.value.replaceAll(at, `@${to.connection.host}:`) }
}

/** The variables that read `from`, set to read `to` instead: Secrets by the matching Secret of
 * `to`, URLs by its host. One change per container that has any; none for the rest. */
export function pointServices(from: Database, to: Repoint, targets: Target[]): Change[] {
  const host = `@${from.connection.host}:`
  const reads = (env: Env, all: Env[]) =>
    databaseOfEnv(env, all, [from]) === from || env.value?.includes(host)
  return targets.flatMap((target) =>
    target.containers.flatMap((container): Change[] => {
      const edits = container.env
        .filter((env) => reads(env, container.env))
        .map((env) => repoint(env, from, to))
        .filter((edit) => edit !== undefined)
      if (edits.length === 0) return []
      return [
        {
          op: "env",
          workload: { kind: target.kind, name: target.name },
          ...(target.containers.length > 1 ? { container: container.name } : {}),
          changes: edits,
        },
      ]
    }),
  )
}
