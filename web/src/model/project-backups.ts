// The backups of a project's data: a row for each database and disk, how far back each comes, what
// a person can do with it, and the causes that stop several. The server concludes; this joins it.
import type { Schemas } from "@/api/client"
import { backupsOn, type Database } from "@/model/databases"
import { diskName, type ProjectDisk } from "@/model/project-disks"
import { serviceTitle } from "@/model/service"
import type { ProviderState } from "@/lib/status"
import { k8upState, labelable, scheduleOf } from "@/model/volume-backups"
import { storedBackups, type StoredBackups } from "@/model/volume-restores"

type Data = Schemas.ProjectBackups

/** `restore` what there is; else `setUp` backups, or start one `now` when they are scheduled. */
export type Offer = "restore" | "setUp" | "now"

/** A backup that may fail, and where it is written. */
export interface Failure {
  name: string
  failing: boolean
  failingSince?: string
  /** Where its failing backups are written, to tell one cause from another. */
  location?: string
}

export interface BackupRow extends Failure {
  key: string
  restorableTo?: string
  /** `none`: no backup covers it. `waiting`: scheduled, and none has finished. */
  standing: "restorable" | "none" | "waiting" | "reading" | "unknown" | "unsupported"
  schedules: { cron: string; paused: boolean }[]
  offers: Offer[]
  /** The component that backs it up is not installed. */
  uninstalled: boolean
}

export type DatabaseRow = BackupRow & { kind: "database"; database: Database }
export type DiskRow = BackupRow & {
  kind: "disk"
  claim: string
  disk: ProjectDisk
  /** The last complete project backup requested a copy of the files. */
  projectCopy: boolean
  /** It has stored backups and no schedule makes new ones. */
  stopped?: boolean
  /** What is stored of it, read when the project's backups name none to restore. */
  stored?: StoredBackups
}

/** What `volumes/{claim}/restores` says of a disk. */
export type StoredRead = "reading" | "unread" | Schemas.VolumeRestores

/** The project's backups only name a time to restore to in the place a schedule names now. A disk
 * without one may still have stored backups. */
export const mayHaveStored = (row: DatabaseRow | DiskRow): row is DiskRow =>
  row.kind === "disk" && !row.uninstalled && (row.standing === "none" || row.standing === "waiting")

export function withStored(row: DiskRow, read: StoredRead): DiskRow {
  if (read === "reading") return { ...row, standing: "reading", offers: [] }
  if (read === "unread" || read.error) return { ...row, standing: "unknown", offers: [] }
  const stored = storedBackups(read)
  const [newest] = stored.restorable
  if (!newest) return { ...row, stored }
  const stopped = !read.schedule
  return {
    ...row,
    stored,
    stopped,
    restorableTo: newest.takenAt,
    standing: "restorable",
    offers: stopped ? ["restore", ...row.offers] : ["restore"],
  }
}

export interface ProjectBackupsSource {
  data: Data | undefined
  databases: readonly Database[]
  disks: readonly ProjectDisk[]
  /** Whether a database's backups can be started: they are known to be off. */
  startable: (database: Database) => boolean
}

function diskRows(data: Data | undefined, disks: readonly ProjectDisk[]): DiskRow[] {
  const volumes = new Map(
    data?.coverage.filter((c) => c.target.kind === "volume").map((c) => [c.target.name, c]),
  )
  return disks.flatMap((disk) =>
    disk.disk.claims
      .filter((claim) => disk.kind !== "database" || volumes.has(claim))
      .map((claim) => diskRow(data, disk, claim, volumes.get(claim))),
  )
}

export function backupRows(source: ProjectBackupsSource): (DatabaseRow | DiskRow)[] {
  const disks = diskRows(source.data, source.disks)
  // A database Zeabur cannot back up is backed up by its disks, when those are volumes.
  const listed = new Set(
    disks.flatMap(({ disk }) => (disk.kind === "database" ? [databaseKey(disk.database)] : [])),
  )
  const databases = source.databases
    .filter((database) => supported(database) || !listed.has(databaseKey(database)))
    .map((database) => databaseRow(source, database))
  return [...databases, ...disks]
}

const listed = (offer: Offer | undefined) => (offer ? [offer] : [])

const databaseKey = (database: Pick<Database, "engine" | "provider" | "name">) =>
  `database/${database.engine}/${database.provider}/${database.name}`

const supported = (database: Database) => !database.unmanaged && !!database.backupAbilities

function databaseRow(source: ProjectBackupsSource, database: Database): DatabaseRow {
  const { standing, schedules, store } = database.backups
  const restorableTo = standing.restorableTo ?? undefined
  return {
    ...databaseFailure(source.data, database.name, standing, store),
    kind: "database",
    key: databaseKey(database),
    database,
    restorableTo,
    standing: databaseStanding(database),
    schedules: schedules.map(({ cron, paused }) => ({ cron, paused })),
    offers: listed(databaseOffer(source, database)),
    uninstalled: standing.state === "notInstalled",
  }
}

function databaseFailure(
  data: Data | undefined,
  name: string,
  standing: Schemas.DatabaseBackupStanding,
  store: Schemas.DatabaseBackupStore | null | undefined,
): Failure {
  const failing = standingFails(standing)
  return {
    name,
    failing,
    failingSince: standing.failingSince ?? undefined,
    location: failing
      ? locationOf(data, store?.secretName ?? undefined, store?.endpoint ?? undefined)
      : undefined,
  }
}

const standingFails = ({ state }: Schemas.DatabaseBackupStanding) =>
  state === "failing" || state === "stalled"

function databaseStanding(database: Database): BackupRow["standing"] {
  const { restorableTo, state } = database.backups.standing
  if (!supported(database)) return "unsupported"
  if (restorableTo) return "restorable"
  if (state === "unknown") return "unknown"
  return backupsOn(database) ? "waiting" : "none"
}

function databaseOffer(source: ProjectBackupsSource, database: Database): Offer | undefined {
  if (!supported(database)) return undefined
  if (database.backups.standing.restorableTo) return "restore"
  if (!backupsOn(database)) return source.startable(database) ? "setUp" : undefined
  const { ready, archiveFailure } = database.backups
  return database.backupAbilities?.onDemand && ready && !archiveFailure ? "now" : undefined
}

function diskRow(
  data: Data | undefined,
  disk: ProjectDisk,
  claim: string,
  coverage: Schemas.BackupCoverage | undefined,
): DiskRow {
  const schedule = data && scheduleOf(data, claim)
  const restorableTo = coverage?.restorableTo ?? undefined
  // Without a schedule of its own, what fails is the whole project's backup.
  const failing = coverage?.state === "failing" && schedule !== undefined
  const tool = data && k8upState(data)
  return {
    kind: "disk",
    key: `disk/${claim}`,
    claim,
    disk,
    name: diskName(disk, serviceTitle),
    restorableTo,
    standing: diskStanding(coverage, schedule),
    failing,
    schedules: scheduleWords(schedule),
    offers: listed(diskOffer(claim, coverage, schedule, tool === "installed")),
    uninstalled: uninstalled(tool, restorableTo),
    location: failing ? diskLocation(data, claim, schedule) : undefined,
    projectCopy: coverage?.projectCopy === true,
  }
}

const diskLocation = (
  data: Data | undefined,
  claim: string,
  schedule: Schemas.BackupSchedule | undefined,
) => locationOf(data, `${claim}-backup`, schedule?.endpoint ?? undefined)

const uninstalled = (tool: ProviderState | undefined, restorableTo: string | undefined) =>
  !restorableTo && tool === "not-installed"

const scheduleWords = (schedule: Schemas.BackupSchedule | undefined) =>
  schedule ? [{ cron: schedule.cron, paused: schedule.paused }] : []

function diskStanding(
  coverage: Schemas.BackupCoverage | undefined,
  schedule: Schemas.BackupSchedule | undefined,
): BackupRow["standing"] {
  if (coverage?.restorableTo) return "restorable"
  // Not read is not the same as none.
  if (!coverage || coverage.state === "unknown") return "unknown"
  return schedule ? "waiting" : "none"
}

function diskOffer(
  claim: string,
  coverage: Schemas.BackupCoverage | undefined,
  schedule: Schemas.BackupSchedule | undefined,
  installed: boolean,
): Offer | undefined {
  if (coverage?.restorableTo) return "restore"
  if (!coverage || coverage.state === "unknown" || !installed) return undefined
  if (!schedule) return labelable(claim) ? "setUp" : undefined
  return schedule.error ? undefined : "now"
}

/** The S3 destination the keys were copied from, else the endpoint; both as the server says. */
const locationOf = (
  data: Data | undefined,
  secret: string | undefined,
  endpoint: string | undefined,
) => (secret ? data?.keysFrom[secret] : undefined) ?? endpoint

export interface Outage<Row extends Failure> {
  location: string
  /** The earliest time one of them stopped, when known. */
  since?: string
  rows: Row[]
}

/** The targets whose backups fail, for Needs attention. */
export const failingCoverage = (coverage: readonly Schemas.BackupCoverage[]) =>
  coverage.filter((c) => (c.standing ? standingFails(c.standing) : c.state === "failing"))

/** The failing backups of each database and disk, and the failing targets that no disk's own
 * schedule stands for, by the name of the disk. */
export function failures(data: Data, disks: readonly ProjectDisk[]) {
  const failing = failingCoverage(data.coverage)
  const all = diskRows(data, disks)
  const named = new Map(all.map((row) => [row.claim, row]))
  const diskOf = ({ kind, name }: Schemas.BackupTarget) =>
    kind === "volume" ? named.get(name) : undefined
  const databases = failing.flatMap(({ target, standing, store }) =>
    standing ? [databaseFailure(data, target.name, standing, store)] : [],
  )
  const rows: Failure[] = [...databases, ...all.filter((row) => row.failing)]
  return {
    rows,
    others: failing
      .filter((c) => !c.standing && !diskOf(c.target)?.failing)
      .map((coverage) => ({
        coverage,
        name: diskOf(coverage.target)?.name ?? coverage.target.name,
      })),
  }
}

/** Places where the backups of two or more are failing: one cause, said once. */
export function outages<Row extends Failure>(rows: readonly Row[]): Outage<Row>[] {
  const places = new Map<string, Row[]>()
  for (const row of rows) {
    if (row.location === undefined) continue
    places.set(row.location, [...(places.get(row.location) ?? []), row])
  }
  return [...places]
    .filter(([, stopped]) => stopped.length > 1)
    .map(([location, stopped]) => ({
      location,
      since: stopped.flatMap((row) => row.failingSince ?? []).toSorted()[0],
      rows: stopped,
    }))
}
