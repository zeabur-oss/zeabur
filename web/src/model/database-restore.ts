// The points a database can be restored to, and moving services between it and its copy. The
// server plans the copy.
import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { databaseOfEnv, type Target } from "@/model/connect"
import type { Database } from "@/model/databases"
import type { TimeRange } from "@/model/restore-form"

type Change = Schemas.Change
type EnvEdit = Schemas.EnvEdit

/** A backup a new database can start from. */
export interface RestorePoint {
  /** The run's name. */
  backup: string
  /** When the backup started, if known: writes after it may not be in it. */
  time?: string
  /** A point in time to recover to, RFC 3339 in UTC, instead of a backup (CloudNativePG). */
  target?: string
  /** The earlier place it is in, when the database now keeps its backups elsewhere. */
  place?: string
}

/** Where `run` is, when that is not where the database keeps its backups now. */
export function earlierPlace(database: Database, run: Schemas.BackupRun): string | undefined {
  const { location } = run
  const { store } = database.backups
  if (!location || !store?.destination) return undefined
  const sameHost = location.endpoint === store.endpoint
  if (sameHost && location.destination === store.destination) return undefined
  return [location.destination, sameHost ? undefined : location.endpoint].filter(Boolean).join(" ")
}

/** The times between which any one can be restored, for a database that archives its log. */
export function recoveryRange(database: Database): TimeRange | undefined {
  const { anyTimeFrom, restorableTo } = database.backups.standing
  if (!anyTimeFrom || !restorableTo) return undefined
  return { from: new Date(anyTimeFrom), to: new Date(restorableTo) }
}

/** What may have left a gap in the log that a restore to `time` needs. */
export function possibleGap(database: Database, time: Date) {
  const found = database.backups.standing.archiveBreak
  if (!found) return undefined
  return found.completeFrom && time >= new Date(found.completeFrom) ? undefined : found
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
      place: earlierPlace(database, r),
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
