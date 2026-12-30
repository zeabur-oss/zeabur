// Restoring a database into a new one, and moving services between the two.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import ArrowCounterClockwiseIcon from "~icons/ph/arrow-counter-clockwise"

import type { Schemas } from "@/api/client"
import { databaseReadersQuery } from "@/api/queries"
import * as zeabur from "@/api/zeabur"
import { useStoreNames } from "@/components/add/taken"
import { useTargets } from "@/components/connect"
import { GateTip, useGate } from "@/components/gate"
import { useDraftPlanner, usePlanner } from "@/components/plan/planner"
import { RestoreForm } from "@/components/restore-form"
import { HideButton, RestoreRow, useShownRestores } from "@/components/restore-rows"
import { RestoreSource } from "@/components/restore-source"
import { useI18n, useT, type Locale, type Translate } from "@/i18n"
import { formatDayTime, formatTime } from "@/lib/format"
import { databaseLink } from "@/lib/place"
import {
  pointInTime,
  pointServices,
  recoveryRange,
  restoredName,
  restoreKin,
  restorePoints,
  type RestorePoint,
} from "@/model/database-restore"
import { nameProblem, type Database } from "@/model/databases"
import type { RestoreChoice } from "@/model/restore-form"
import { Alert, AlertDescription, AlertTitle } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"

/** The form that restores `database` into a new one, from the backup `start` when one is chosen. */
export function DatabaseRestore({
  project,
  database,
  start,
  onClose,
}: {
  project: string
  database: Database
  start?: string
  onClose: () => void
}) {
  const { t, locale } = useI18n()
  const taken = useStoreNames(project)
  const points = restorePoints(database)
  const plan = async (choice: RestoreChoice) => {
    const point = pointOf(points, choice)
    const name = choice.into.type === "new" ? choice.into.name : database.name
    const { changes } = await zeabur.planDatabaseRestore(project, database.engine, database.name, {
      name,
      from: point.target
        ? { type: "time", at: point.target }
        : { type: "backup", name: point.backup },
    })
    return {
      title: t("db.restore.plan", database.name, name),
      changes,
      notes: restoreNotes(t, locale, point, changes),
    }
  }
  return (
    <RestoreForm
      project={project}
      name={database.name}
      moments={points.map((p) => ({ id: p.backup, at: p.time, place: p.place }))}
      place={database.backups.store?.destination ?? undefined}
      range={recoveryRange(database)}
      start={start}
      note={(backup) => {
        const gap = database.backups.standing.archiveBreak
        if (backup || !gap) return undefined
        const why = t(`restore.db.${gap.reason}`, formatDayTime(gap.at, locale))
        // Otherwise the form already offers the times after the gap.
        return gap.completeFrom
          ? why
          : [why, t("sentence.database.restoreAfterBackup")].join(t("common.gap"))
      }}
      source={(backup) =>
        backup?.place ? (
          <RestoreSource
            place={backup.place}
            secret={database.backups.store?.secretName ?? undefined}
            note={t("restore.db.earlierKeys", database.name)}
          />
        ) : null
      }
      newName={{
        label: t("db.restore.name"),
        initial: freeName(restoredName(database.name, new Date()), taken),
        problem: (name) => {
          const problem = nameProblem(name, taken)
          return problem && t(`db.name.${problem}`)
        },
      }}
      steps={(when, _into, name) => [
        t("restore.db.create", name, when),
        t("restore.db.unchanged", database.name),
        t("restore.db.check"),
      ]}
      missing={() => t("restore.db.missing")}
      plan={plan}
      onClose={onClose}
    />
  )
}

/** `name`, or the first of `name-2`, `name-3`… nothing has. */
function freeName(name: string, taken: string[]): string {
  let free = name
  for (let n = 2; taken.includes(free); n += 1) free = `${name}-${n}`
  return free
}

function pointOf(points: RestorePoint[], choice: RestoreChoice): RestorePoint {
  const backup = points.find((p) => p.backup === choice.backup?.id)
  return backup ?? pointInTime(new Date(choice.at ?? ""))
}

function restoreNotes(
  t: Translate,
  locale: Locale,
  point: RestorePoint,
  changes: Schemas.Change[],
) {
  const instant = point.target
    ? [t("db.restore.instant", formatTime(point.target, locale), point.target)]
    : []
  const copied = changes.flatMap((change) =>
    change.op === "create" && change.copyFrom && change.object
      ? [t("db.restore.copiedSecret", change.copyFrom.secret, change.object.metadata.name ?? "")]
      : [],
  )
  return [...instant, ...copied]
}

/** The rows of the databases restored from `database`. */
export function DatabaseRestores({
  project,
  database,
  all,
}: {
  project: string
  database: Database
  all: Database[]
}) {
  const { copies } = restoreKin(database, all)
  const { shown, hide } = useShownRestores(
    copies,
    (copy) =>
      `${project}/${copy.engine}/${copy.name}/${copy.createdAt ?? ""}/${copy.restored?.stage}`,
  )
  return (
    <>
      {shown.map((copy) => (
        <CopyRow
          key={copy.name}
          project={project}
          database={database}
          copy={copy}
          onHide={() => hide(copy)}
        />
      ))}
    </>
  )
}

const servicesOf = (changes: ReturnType<typeof pointServices>) => [
  ...new Set(changes.map((c) => (c.op === "env" ? (c.workload?.name ?? "") : ""))),
]

interface CopyProps {
  project: string
  database: Database
  copy: Database
  onHide: () => void
}

function restoreFailure(t: Translate, locale: Locale, copy: Database) {
  const { cause, takenAt } = copy.restored ?? {}
  if (cause === "noEarlierBackup" && takenAt)
    return t("restore.db.noEarlierBackup", copy.name, formatDayTime(takenAt, locale))
  // A failed database already has its own reason. A running MariaDB copy failed at its restore Job.
  if (copy.engine === "mariadb" && copy.status.word !== "failed" && copy.restored)
    return t("restore.db.mariaFailed", copy.restored.from)
  return copy.restored?.failure?.message ?? copy.message
}

function CopyRow(props: CopyProps) {
  const { t, locale } = useI18n()
  const { copy, onHide } = props
  const from = useDataFrom(copy)
  const stage = copy.restored?.stage
  if (stage === "restoring")
    return (
      <RestoreRow
        tone="progress"
        title={t("restore.db.creating", copy.name)}
        sub={[from, t("restore.mayLeave")]}
      />
    )
  if (stage === "failed")
    return (
      <RestoreRow
        tone="fail"
        title={t("restore.db.failed", copy.name)}
        sub={[restoreFailure(t, locale, copy)]}
      >
        <HideButton onHide={onHide} />
        <OpenDatabase {...props} />
        <TryAgain project={props.project} copy={copy} />
      </RestoreRow>
    )
  if (!stage) return null
  return <FinishedCopy {...props} />
}

function useDataFrom(copy: Database) {
  const { t, locale } = useI18n()
  const at = copy.restored?.takenAt
  return at && t("restore.dataFrom", formatDayTime(at, locale))
}

function OpenDatabase({ project, copy }: CopyProps) {
  const t = useT()
  return (
    <Button
      variant={copy.restored?.stage === "unknown" ? "default" : "secondary"}
      size="sm"
      nativeButton={false}
      render={<Link {...databaseLink(project, copy)} />}
    >
      {t("restore.db.open")}
    </Button>
  )
}

/** Restores the same backup into `copy` again, when only its restore failed. */
function TryAgain({
  project,
  copy,
  primary,
}: {
  project: string
  copy: Database
  primary?: boolean
}) {
  const { t, locale } = useI18n()
  const planner = useDraftPlanner(project)
  const gate = useGate(project, "changeDatabases")
  const plan = () => {
    const at = copy.restored?.takenAt
    const says = [
      t("db.restore.againFrom", copy.name, at ? formatDayTime(at, locale) : undefined),
      t("db.restore.againReplaces", copy.name),
    ]
    planner.ask(zeabur.planDatabaseRestoreAgain(project, copy.engine, copy.name), {
      title: t("db.restore.again", copy.name),
      summary: { lines: [says.join(t("common.gap"))], action: t("db.restore.againAction") },
    })
  }
  return (
    <>
      {copy.engine === "mongodb" && copy.restored?.failure ? (
        <GateTip gate={gate}>
          <Button variant={primary ? "default" : "secondary"} size="sm" onClick={plan}>
            {t("common.retry")}
          </Button>
        </GateTip>
      ) : null}
      {planner.dialog}
    </>
  )
}

/** The services that read `database`. The names say it all only when it is `known`. */
function useReaders(project: string, database: Database) {
  const { data, isPending, isError } = useQuery(databaseReadersQuery(project, database))
  const known = !isError && data?.errors.length === 0
  return {
    names: (data?.items ?? []).map((service) => service.name),
    state: isPending ? "loading" : known ? "known" : "unknown",
  }
}

function unknownHint(t: Translate, copy: Database) {
  const error = copy.restored?.unread
  if (error?.code === 403) return t("restore.db.denied")
  const gone = !error && copy.engine === "mariadb"
  return [gone && t("restore.db.jobGone"), error?.message, t("restore.db.unknownHint")]
    .filter(Boolean)
    .join(t("common.gap"))
}

/** What a finished copy says first. A restore nobody can confirm says so. */
function finished(t: Translate, copy: Database) {
  if (copy.restored?.stage === "restored")
    return { tone: "ok", title: t("restore.db.done", copy.name) } as const
  return {
    tone: "warn",
    title: t("restore.db.unknown", copy.name),
    hint: unknownHint(t, copy),
  } as const
}

/** The copy is there: the services move over, and can move back. */
function FinishedCopy(props: CopyProps) {
  const t = useT()
  const { project, database, copy, onHide } = props
  const targets = useTargets(project)
  const from = useDataFrom(copy)
  const over = pointServices(database, copy, targets)
  const back = pointServices(copy, database, targets)
  const readers = useReaders(project, database)
  const { tone, title, hint } = finished(t, copy)
  if (readers.names.length > 0)
    return (
      <RestoreRow
        tone={tone}
        title={title}
        note={hint}
        sub={[from, t("restore.stillOriginal", t("common.list", readers.names))]}
      >
        <OpenDatabase {...props} />
        {over.length > 0 ? (
          <MoveServices
            project={project}
            from={database}
            to={copy}
            changes={over}
            label={t("restore.move", servicesOf(over))}
            primary={!hint}
          />
        ) : null}
        <HideButton onHide={onHide} />
      </RestoreRow>
    )
  if (back.length > 0 && readers.state !== "loading")
    return <MovedCopy {...props} back={back} readersKnown={readers.state === "known"} />
  return (
    <RestoreRow tone={tone} title={title} note={hint} sub={[from]}>
      <HideButton onHide={onHide} />
      <OpenDatabase {...props} />
    </RestoreRow>
  )
}

/** The services read the copy now. */
function MovedCopy({
  back,
  readersKnown,
  ...props
}: CopyProps & { back: ReturnType<typeof pointServices>; readersKnown: boolean }) {
  const t = useT()
  const { project, database, copy, onHide } = props
  const { tone, title, hint } = finished(t, copy)
  return (
    <RestoreRow
      tone={tone}
      title={t("restore.moved", t("common.list", servicesOf(back)), copy.name)}
      note={hint}
      sub={[
        hint && title,
        t(readersKnown ? "restore.originalKept" : "db.restored.readersUnknown", database.name),
      ]}
    >
      {hint ? <OpenDatabase {...props} /> : null}
      <HideButton onHide={onHide} />
      <MoveServices
        project={project}
        from={copy}
        to={database}
        changes={back}
        label={t("restore.moveBack")}
      />
    </RestoreRow>
  )
}

/** Points the services that read `from` to `to`. */
function MoveServices({
  project,
  from,
  to,
  changes,
  label,
  primary,
}: {
  project: string
  from: Database
  to: Database
  changes: ReturnType<typeof pointServices>
  label: string
  primary?: boolean
}) {
  const t = useT()
  const planner = usePlanner(project)
  const gate = useGate(project, "changeServices")
  // A stopped database would leave the services without one.
  if (to.status.word !== "ready")
    return <p className="type-meta text-muted-foreground">{t("db.restored.waiting", to.name)}</p>
  return (
    <>
      <GateTip gate={gate}>
        <Button
          variant={primary ? "default" : "secondary"}
          size="sm"
          onClick={() =>
            planner.plan({
              title: t("db.restored.pointTitle", to.name),
              changes,
              notes: [t("db.restored.keep", from.name)],
            })
          }
        >
          {label}
        </Button>
      </GateTip>
      {planner.dialog}
    </>
  )
}

/** On a restored database's own page: where it came from and how the restore went. */
export function Restored({
  project,
  database,
  all,
}: {
  project: string
  database: Database
  all: Database[]
}) {
  const t = useT()
  const { source } = restoreKin(database, all)
  if (!database.restored) return null
  const props = { project, database, restored: database.restored, source }
  if (database.restored.stage === "restoring")
    return (
      <Alert variant="info" role="note">
        <ArrowCounterClockwiseIcon aria-hidden="true" />
        <AlertTitle>{t("restore.db.creating", database.name)}</AlertTitle>
        <AlertDescription>{t("restore.mayLeave")}</AlertDescription>
      </Alert>
    )
  if (database.restored.stage === "failed") return <RestoredFailed {...props} />
  return <RestoredSteps {...props} />
}

interface RestoredProps {
  project: string
  database: Database
  restored: NonNullable<Database["restored"]>
  /** The original, when it is still there. */
  source?: Database
}

function RestoredFailed({ project, database, restored, source }: RestoredProps) {
  const { t, locale } = useI18n()
  const reason = restoreFailure(t, locale, database)
  return (
    <Alert variant="destructive" role="note">
      <ArrowCounterClockwiseIcon aria-hidden="true" />
      <AlertTitle>{t("restore.db.failed", database.name)}</AlertTitle>
      <AlertDescription>
        <p>
          {t("db.restored.incomplete")}
          {source ? (
            <>
              {" "}
              <Link {...databaseLink(project, source)} className="underline">
                {t("db.restored.open", restored.from)}
              </Link>
            </>
          ) : null}
        </p>
        {reason ? <p className="wrap-anywhere">{reason}</p> : null}
        {restored.failure ? <TryAgain project={project} copy={database} primary /> : null}
      </AlertDescription>
    </Alert>
  )
}

/** What is left to do, in order: point the services, check them, delete the original. */
function RestoredSteps({ project, database, restored, source }: RestoredProps) {
  const { t, locale } = useI18n()
  const { from, takenAt } = restored
  const unknown = restored.stage === "unknown"
  return (
    <Alert variant={unknown ? "warn" : "info"} role="note">
      <ArrowCounterClockwiseIcon aria-hidden="true" />
      <AlertTitle>
        {unknown
          ? t("restore.db.unknown", database.name)
          : t("db.restored.from", from, takenAt ? formatTime(takenAt, locale) : "—")}
      </AlertTitle>
      <AlertDescription>
        <ol className="flex list-decimal flex-col gap-1.5 pl-5">
          {unknown ? <li>{unknownHint(t, database)}</li> : null}
          {source ? <PointStep project={project} here={database} original={source} /> : null}
          <li>{t("db.restored.check", database.name)}</li>
          {source ? (
            <li>
              {t("db.restored.remove", from)}{" "}
              <Link {...databaseLink(project, source)} className="underline">
                {t("db.restored.open", from)}
              </Link>
            </li>
          ) : null}
        </ol>
      </AlertDescription>
    </Alert>
  )
}

/** What the first step says; nothing when its button says enough. */
function pointLine(
  t: Translate,
  here: Database,
  original: string,
  { names, state }: ReturnType<typeof useReaders>,
  canPoint: boolean,
) {
  if (!canSwitchTo(here)) return t("db.restored.waiting", here.name)
  if (names.length > 0) return t("db.restored.readers", original, t("common.list", names))
  if (state === "unknown") return t("db.restored.readersUnknown", original)
  return canPoint ? undefined : t("db.restored.noReaders", original, here.name)
}

const canSwitchTo = ({ status, restored }: Database) =>
  status.word === "ready" && (restored?.stage === "restored" || restored?.stage === "unknown")

/** Who still reads the original, and the change that points them here. */
function PointStep({
  project,
  here,
  original,
}: {
  project: string
  here: Database
  original: Database
}) {
  const t = useT()
  const planner = usePlanner(project)
  const gate = useGate(project, "changeServices")
  const changes = pointServices(original, here, useTargets(project))
  const readers = useReaders(project, original)
  const ready = canSwitchTo(here)
  if (ready && readers.state === "loading") return null
  const plan = () =>
    planner.plan({
      title: t("db.restored.pointTitle", here.name),
      changes,
      notes: [t("db.restored.keep", original.name)],
    })
  return (
    <li>
      {pointLine(t, here, original.name, readers, changes.length > 0)}
      {ready && changes.length > 0 ? (
        <div className="mt-1.5">
          <GateTip gate={gate}>
            <Button variant="secondary" size="sm" onClick={plan}>
              {t("db.restored.point")}
            </Button>
          </GateTip>
        </div>
      ) : null}
      {planner.dialog}
    </li>
  )
}
