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
  /** A point in time to recover to, RFC 3339 in UTC, instead of a backup. */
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

/** The server accounts for the archive lag on both sides of a break. */
export function recoveryRange(database: Database): TimeRange | undefined {
  const { anyTime, anyTimeFrom, restorableTo, archiveBreak, beforeBreakTo } =
    database.backups.standing
  if (!anyTime || !restorableTo) return undefined
  const from = anyTimeFrom ? new Date(anyTimeFrom) : undefined
  const to = new Date(restorableTo)
  if (!archiveBreak) return { from, to }
  const end = beforeBreakTo && new Date(beforeBreakTo)
  const earlier = end && (!from || end >= from) ? { from, to: end < to ? end : to } : undefined
  const start = archiveBreak.completeFrom && new Date(archiveBreak.completeFrom)
  if (!start || start > to) return earlier
  return { from: from && from > start ? from : start, to, earlier }
}

/** A time as RFC 3339 in UTC, to the second. */
const utcInstant = (time: Date) => time.toISOString().replace(/\.\d{3}Z$/, "Z")

/** `time` as an `<input type="datetime-local">` value, to the second, in UTC or the viewer's zone. */
export function inputTime(time: Date, utc: boolean): string {
  const shown = utc ? time : new Date(time.getTime() - time.getTimezoneOffset() * 60_000)
  return shown.toISOString().slice(0, 19)
}

/** The instants with this clock reading. A clock change need not be a whole hour. */
export function inputInstants(text: string, utc: boolean): Date[] {
  const wall = new Date(`${text}Z`)
  if (!Number.isFinite(wall.getTime())) return []
  const normalized = text.length === 16 ? `${text}:00` : text
  const offsets = utc
    ? [0]
    : [-1, 0, 1].map((days) => new Date(wall.getTime() + days * 86_400_000).getTimezoneOffset())
  return [...new Set(offsets)]
    .map((minutes) => new Date(wall.getTime() + minutes * 60_000))
    .filter((time) => Number.isFinite(time.getTime()) && inputTime(time, utc) === normalized)
}

export function timeOfInput(text: string, utc: boolean, previous?: Date): Date | undefined {
  const choices = inputInstants(text, utc)
  return (
    choices.find((at) => at.getTimezoneOffset() === previous?.getTimezoneOffset()) ?? choices[0]
  )
}

export function utcOffset(time: Date): string {
  const minutes = -time.getTimezoneOffset()
  const part = (n: number) => String(n).padStart(2, "0")
  return `UTC${minutes < 0 ? "-" : "+"}${part(Math.floor(Math.abs(minutes) / 60))}:${part(Math.abs(minutes) % 60)}`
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
    const { key } = env.source
    if (!name || !key || name === env.source.name) return undefined
    return { op: "set", name: env.name, valueFrom: { secretKeyRef: { name, key } } }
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
