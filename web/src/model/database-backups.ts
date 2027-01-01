import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import type { Translate } from "@/i18n"
import { type BackupTime, newTime, timeWords } from "@/lib/backup-time"
import { fits } from "@/model/rules"
import { AWS_KEYS, needsKeys, type S3Target } from "@/model/s3-destinations"
import { unreadAsWhole } from "@/lib/status"
import type { Database, Engine } from "@/model/databases"

export interface BackupTarget extends S3Target {
  time: BackupTime
  /** How many days of backups to keep. */
  keepDays: number
}

/** The days of backups a database keeps, as the cluster's backups. */
const KEEP_DAYS = rules["BackupsPlanRequest.schedule.keepDays"]

const MAX_KEEP_DAYS = KEEP_DAYS.maximum

export const newBackupTarget = (): BackupTarget => ({
  endpoint: "",
  bucket: "",
  path: "",
  region: "",
  accessKey: "",
  secretKey: "",
  time: newTime(),
  keepDays: KEEP_DAYS.default,
})

export type TargetProblem = "endpoint" | "bucket" | "keys" | "keep"

/** What is wrong with the form; with `keysExist`, keys left empty keep the Secret's. */
export function targetProblems(target: BackupTarget, keysExist = false): TargetProblem[] {
  const problems: TargetProblem[] = []
  if (!/^https?:\/\/[^\s/]+/.test(target.endpoint.trim())) problems.push("endpoint")
  if (!fits(target.bucket.trim(), rules["BackupsPlanRequest.location.bucket"]))
    problems.push("bucket")
  if (needsKeys(target) && !keepsKeys(target, keysExist)) problems.push("keys")
  if (
    !Number.isInteger(target.keepDays) ||
    target.keepDays < KEEP_DAYS.minimum ||
    target.keepDays > MAX_KEEP_DAYS
  )
    problems.push("keep")
  return problems
}

/** The names Zeabur gives what backs a database up. */
export const backupNames = (name: string) => ({
  secret: `${name}-backups-s3`,
  store: `${name}-backups`,
  schedule: `${name}-scheduled`,
  account: `${name}-backup`,
})

const folder = (target: BackupTarget, name: string) =>
  target.path.trim().replace(/^\/+|\/+$/g, "") || name

/** The engines Zeabur backs up to S3. */
export type BackupEngine = Exclude<Engine, "dragonfly">

export const backsUp = (engine: Engine): engine is BackupEngine => engine !== "dragonfly"

/** Whether the page asks to set up backups: Zeabur backs up the engine, the database is not one
 * Zeabur did not create, and no backup store is in use yet. */
export const asksForBackups = (database: Database) =>
  backsUp(database.engine) &&
  !database.unmanaged &&
  !unreadAsWhole(database.errors) &&
  !database.backups.store?.inUse

/** The database's engine, for a database that `backsUp`. */
const backupEngine = (database: Database) => database.engine as BackupEngine

/** Whether its operator never deletes a backup: the person sets a lifecycle rule on the bucket. */
export const keepsEverything = (database: Database) =>
  database.backupAbilities?.keeps === "everything"

/** Whether its operator names the folder in the bucket itself: `moco/<namespace>/<name>`. */
export const fixedFolder = (database: Database) => database.backupAbilities?.folder === false

/** The keys of the backups' Secret, and the key of the region where the Secret holds it. */
const SECRET_KEYS: Record<
  BackupEngine,
  { accessKeyId: string; secretAccessKey: string; region?: string }
> = {
  postgresql: {
    accessKeyId: "ACCESS_KEY_ID",
    secretAccessKey: "ACCESS_SECRET_KEY",
    region: "REGION",
  },
  mongodb: AWS_KEYS,
  mysql: { ...AWS_KEYS, region: "AWS_REGION" },
  mariadb: { ...AWS_KEYS, region: "AWS_REGION" },
}

/** Engines whose region only the keys Secret holds, so the page cannot show it. */
export const regionInSecret = (engine: Engine) => engine === "postgresql" || engine === "mysql"

/** The name of the object Zeabur keeps the destination in, as `Store.name` says it. */
const storeName = (database: Database) => {
  const names = backupNames(database.name)
  const name: Record<BackupEngine, string> = {
    postgresql: names.store,
    mongodb: "backups",
    mysql: names.store,
    mariadb: names.schedule,
  }
  return name[backupEngine(database)]
}

/** The database's backups are the ones Zeabur set up, so its form can change them. */
export function ownBackups(database: Database) {
  const store = database.backups.store
  if (!store || store.secretName !== backupNames(database.name).secret) return false
  const name = storeName(database)
  return (
    store.name === name ||
    (database.engine === "mariadb" &&
      store.name.startsWith(database.name + "-") &&
      /^[0-9a-f]{8}$/.test(store.name.slice(database.name.length + 1)))
  )
}

/** Whole days in a duration such as "7d" or "168h". */
export function daysOf(duration: string) {
  const days = /^(\d+)d$/.exec(duration)?.[1]
  if (days) return Number(days)
  const hours = Number(/^(\d+)h$/.exec(duration)?.[1] ?? Number.NaN)
  return hours % 24 === 0 ? hours / 24 : undefined
}

/** The form as the database's backups are, with no keys: the keys Secret stays. */
export const currentTarget = (database: Database): BackupTarget => ({
  ...newBackupTarget(),
  ...database.backups.current,
})

/** The keys Secret exists and the form names no other keys, so the Secret stays. */
const keepsKeys = (target: BackupTarget, keysExist: boolean) =>
  keysExist &&
  target.destination === undefined &&
  target.accessKey.trim() === "" &&
  target.secretKey.trim() === ""

/** The keys Secret, by its `keys`, holds the region. */
const holdsRegion = (database: Database, keys: string[]) => {
  const key = SECRET_KEYS[backupEngine(database)].region
  return key !== undefined && keys.includes(key)
}

/** Whether the keys Secret exists, by its values (`data`) or by the project's Secrets as listed,
 * and whether it holds the region. A Secret the person may list but not read is taken to hold it,
 * as Zeabur writes it. */
export function backupKeys(
  database: Database,
  data?: Record<string, string>,
  listed?: Schemas.ObjectList,
) {
  if (data !== undefined)
    return { keysExist: true, regionSaved: holdsRegion(database, Object.keys(data)) }
  const secret = backupNames(database.name).secret
  const keysExist = (listed?.items ?? []).some(
    (kind) => kind.resource === "secrets" && kind.items.some((o) => o.name === secret),
  )
  return { keysExist, regionSaved: keysExist }
}

/** The keys the form sends: a destination's, typed ones, or none to keep the keys Secret's. */
function formKeys(target: BackupTarget, keysExist: boolean): Schemas.BackupKeys | undefined {
  if (target.destination !== undefined) return { type: "destination", name: target.destination }
  if (keepsKeys(target, keysExist)) return undefined
  return { type: "typed", accessKey: target.accessKey.trim(), secretKey: target.secretKey.trim() }
}

/** The form that backs the database up as `target` says. `keysExist` says the keys Secret
 * exists, so empty keys keep its keys. */
export const backupsForm = (
  target: BackupTarget,
  keysExist = false,
): Schemas.DatabaseBackupsForm => ({
  endpoint: target.endpoint.trim(),
  bucket: target.bucket.trim(),
  path: target.path.trim(),
  region: target.region.trim(),
  keys: formKeys(target, keysExist),
  time: target.time,
  keepDays: target.keepDays,
})

/** Engines whose database restarts once its backups are turned on or off: a sidecar or new
 * arguments. */
const restartsForBackups = (engine: Engine) => engine === "postgresql" || engine === "mongodb"

const where = (database: Database, target: BackupTarget) => {
  const namespace = database.origin.namespace ?? ""
  const path = fixedFolder(database)
    ? `moco/${namespace}/${database.name}`
    : folder(target, database.name)
  return `s3://${target.bucket.trim()}/${path} (${target.endpoint.trim()})`
}

/** The destination changes: another bucket, folder, endpoint or region. */
function moves(database: Database, target: BackupTarget, current: BackupTarget) {
  const region = target.region.trim()
  return (
    target.bucket.trim() !== current.bucket ||
    target.endpoint.trim() !== current.endpoint ||
    (!fixedFolder(database) && folder(target, database.name) !== folder(current, database.name)) ||
    (region !== current.region && (region !== "" || !regionInSecret(database.engine)))
  )
}

function keysLine(t: Translate, database: Database, target: BackupTarget, keysExist: boolean) {
  const secret = backupNames(database.name).secret
  if (target.destination !== undefined)
    return [
      t(keysExist ? "db.backup.saidCopyKeys" : "confirm.copyS3Keys", secret, target.destination),
    ]
  if (!keysExist) return [t("db.backup.saidKeys", secret)]
  return keepsKeys(target, keysExist) ? [] : [t("db.backup.saidNewKeys", secret)]
}

/** What `backupsForm` does, in the form's words. */
export function backupsSummary(
  t: Translate,
  database: Database,
  target: BackupTarget,
  keysExist = false,
) {
  const on = backupsOn(database)
  const restarts = !on && restartsForBackups(database.engine)
  return {
    lines: [
      t("db.backup.said", database.name, timeWords(t, target.time), where(database, target)),
      keepsEverything(database)
        ? t("db.backup.keepsEverything")
        : t("db.backup.saidKeep", target.keepDays),
      ...keysLine(t, database, target, keysExist),
      ...(restarts ? [t("db.backup.saidRestart", database.name)] : []),
    ],
    action: t(on ? "db.backup.change" : "db.backup.setUp"),
  }
}

/** What `backupsForm` costs that its lines do not say. */
export function backupsNotes(t: Translate, database: Database, target: BackupTarget) {
  const current = ownBackups(database) ? currentTarget(database) : undefined
  if (!current || !moves(database, target, current)) return []
  const moved = t("db.backup.moved", where(database, current))
  if (database.engine === "postgresql")
    return [moved, t("db.backup.movedList"), t("db.backup.movedPitr")]
  const notes = [moved, t("db.backup.movedKeys")]
  if (database.engine === "mariadb") notes.push(t("db.backup.movedCleanup"))
  return notes
}

/** What turning backups off does, in the form's words. */
export function turnOffSummary(t: Translate, database: Database) {
  const current = currentTarget(database)
  return {
    lines: [
      t("db.backup.saidOff", database.name, where(database, current)),
      t("db.backup.saidOffKept", backupNames(database.name).secret),
      ...(restartsForBackups(database.engine)
        ? [t("db.backup.saidOffRestart", database.name)]
        : []),
    ],
    action: t("db.backup.turnOff"),
  }
}

/** What a backup now does, in the form's words. */
export function backUpNowSummary(t: Translate, database: Database) {
  const destination = database.backups.store?.destination
  return {
    lines: [
      destination
        ? t("db.backup.saidNow", database.name, destination)
        : t("db.backup.planNow", database.name),
    ],
    action: t("db.backup.now"),
  }
}

/** What removing a backup record does, in the form's words. */
export function removeBackupSummary(t: Translate, run: Schemas.BackupRun) {
  return {
    lines: [t("db.backup.saidRemove", run.name)],
    action: t("db.backup.remove"),
  }
}

/** Whether backups can be taken now: a target is set and in use. */
export const backupsOn = (database: Database) => database.backups.store?.inUse === true

/** The newest run that read, if any. */
export const lastRun = (database: Database) => database.backups.runs.find((r) => !r.error)

/** Whether a field of the database or its store that says how backups are set up does not read,
 * so no backup change is made over it. */
export const backupFieldsUnknown = (database: Database) =>
  (database.backups.errors?.length ?? 0) > 0
