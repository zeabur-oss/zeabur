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

export interface BackupRow {
  key: string
  name: string
  restorableTo?: string
  /** `none`: no backup covers it. `waiting`: scheduled, and none has finished. */
  standing: "restorable" | "none" | "waiting" | "reading" | "unknown" | "unsupported"
  failing: boolean
  failingSince?: string
  schedules: { cron: string; paused: boolean }[]
  offers: Offer[]
  /** The component that backs it up is not installed. */
  uninstalled: boolean
  /** Where its failing backups are written, to tell one cause from another. */
  location?: string
}

export type DatabaseRow = BackupRow & { kind: "database"; database: Database }
export type DiskRow = BackupRow & {
  kind: "disk"
  claim: string
  disk: ProjectDisk
  /** The whole-project backup covers its files. */
  inProject: boolean
  /** A finished whole-project backup covers them. */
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

export function backupRows(source: ProjectBackupsSource): (DatabaseRow | DiskRow)[] {
  const volumes = new Map(
    source.data?.coverage.filter((c) => c.target.kind === "volume").map((c) => [c.target.name, c]),
  )
  const disks = source.disks.flatMap((disk) =>
    disk.disk.claims
      .filter((claim) => disk.kind !== "database" || volumes.has(claim))
      .map((claim) => diskRow(source.data, disk, claim, volumes.get(claim))),
  )
  // A database Zeabur cannot back up is backed up by its disks, when those are volumes.
  const listed = new Set(disks.map((row) => (row.disk.kind === "database" ? row.disk.database : 0)))
  const databases = source.databases
    .filter((database) => supported(database) || !listed.has(database))
    .map((database) => databaseRow(source, database))
  return [...databases, ...disks]
}

const listed = (offer: Offer | undefined) => (offer ? [offer] : [])

const supported = (database: Database) => !database.unmanaged && !!database.backupAbilities

function databaseRow(source: ProjectBackupsSource, database: Database): DatabaseRow {
  const { standing, schedules, store } = database.backups
  const restorableTo = standing.restorableTo ?? undefined
  const failing = standing.state === "failing" || standing.state === "stalled"
  return {
    kind: "database",
    key: `database/${database.engine}/${database.provider}/${database.name}`,
    database,
    name: database.name,
    restorableTo,
    standing: databaseStanding(database),
    failing,
    failingSince: standing.failingSince ?? undefined,
    schedules: schedules.map(({ cron, paused }) => ({ cron, paused })),
    offers: listed(databaseOffer(source, database)),
    uninstalled: standing.state === "notInstalled",
    location: failing
      ? locationOf(source.data, store?.secretName ?? undefined, store?.endpoint ?? undefined)
      : undefined,
  }
}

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
    inProject: copiedByVelero(coverage),
    projectCopy: copiedByVelero(coverage) && projectRestorable(data),
  }
}

const projectRestorable = (data: Data | undefined) =>
  data?.coverage.some((c) => c.target.kind === "namespace" && !!c.restorableTo) ?? false

const diskLocation = (
  data: Data | undefined,
  claim: string,
  schedule: Schemas.BackupSchedule | undefined,
) => locationOf(data, `${claim}-backup`, schedule?.endpoint ?? undefined)

const uninstalled = (tool: ProviderState | undefined, restorableTo: string | undefined) =>
  !restorableTo && tool === "not-installed"

const scheduleWords = (schedule: Schemas.BackupSchedule | undefined) =>
  schedule ? [{ cron: schedule.cron, paused: schedule.paused }] : []

const copiedByVelero = (coverage: Schemas.BackupCoverage | undefined) =>
  coverage?.scheduledBy.some((by) => by.startsWith("velero:")) ?? false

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

export interface Outage {
  location: string
  /** The earliest time one of them stopped, when known. */
  since?: string
  rows: (DatabaseRow | DiskRow)[]
}

/** The targets that none of `rows` is about. */
export function unlisted(
  coverage: readonly Schemas.BackupCoverage[],
  rows: readonly (DatabaseRow | DiskRow)[],
): Schemas.BackupCoverage[] {
  const target = (kind: string, name: string, engine?: string | null) =>
    [kind, engine ?? "", name].join("/")
  const listed = new Set(
    rows.map((row) =>
      row.kind === "disk"
        ? target("volume", row.claim)
        : target("database", row.database.name, row.database.engine),
    ),
  )
  return coverage.filter(({ target: t }) => !listed.has(target(t.kind, t.name, t.engine)))
}

/** Places where the backups of two or more are failing: one cause, said once. */
export function outages(rows: (DatabaseRow | DiskRow)[]): Outage[] {
  const places = new Map<string, (DatabaseRow | DiskRow)[]>()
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
