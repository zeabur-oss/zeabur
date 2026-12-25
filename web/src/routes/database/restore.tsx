// Restoring a database into a new one, and moving services between the two.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import ArrowCounterClockwiseIcon from "~icons/ph/arrow-counter-clockwise"

import type { Schemas } from "@/api/client"
import { databasesQuery } from "@/api/queries"
import * as zeabur from "@/api/zeabur"
import { useStoreNames } from "@/components/add/taken"
import { useTargets } from "@/components/connect"
import { GateTip, useGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { RestoreForm } from "@/components/restore-form"
import { HideButton, RestoreRow, RestoreRows, useShownRestores } from "@/components/restore-rows"
import { useI18n, useT, type Locale, type Translate } from "@/i18n"
import { formatDayTime, formatTime } from "@/lib/format"
import { databaseLink } from "@/lib/place"
import {
  placeUnknown,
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
      moments={points.map((p) => ({ id: p.backup, at: p.time }))}
      range={recoveryRange(database)}
      rangeNote={rangeNote(t, locale, database)}
      start={start}
      note={(backup) => (placeUnknown(database, backup) ? t("restore.db.placeUnknown") : undefined)}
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

/** Why not every time since the oldest backup can be chosen. */
function rangeNote(t: Translate, locale: Locale, database: Database) {
  const found = database.backups.standing.archiveBreak
  return found ? t(`restore.db.${found.reason}`, formatDayTime(found.at, locale)) : undefined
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

/** The databases restored from this one: how far each is, and moving the services over. */
export function DatabaseRestores({ project, database }: { project: string; database: Database }) {
  const all = useQuery(databasesQuery(project)).data?.items ?? []
  const { copies } = restoreKin(database, all)
  const { shown, hide } = useShownRestores(
    copies,
    (copy) => `${project}/${copy.engine}/${copy.name}/${copy.createdAt ?? ""}`,
  )
  return (
    <RestoreRows>
      {shown.map((copy) => (
        <CopyRow
          key={copy.name}
          project={project}
          database={database}
          copy={copy}
          onHide={() => hide(copy)}
        />
      ))}
    </RestoreRows>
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

function CopyRow(props: CopyProps) {
  const t = useT()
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
      <RestoreRow tone="fail" title={t("restore.db.failed", copy.name)} sub={[copy.message]}>
        <HideButton onHide={onHide} />
        <OpenDatabase {...props} />
      </RestoreRow>
    )
  if (stage !== "restored")
    return (
      <RestoreRow
        tone="warn"
        title={t("restore.db.unknown", copy.name)}
        sub={[t("restore.db.unknownHint")]}
      >
        <HideButton onHide={onHide} />
        <OpenDatabase {...props} />
      </RestoreRow>
    )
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
      variant="secondary"
      size="sm"
      nativeButton={false}
      render={<Link {...databaseLink(project, copy)} />}
    >
      {t("restore.db.open")}
    </Button>
  )
}

/** The copy is there: the services move over, and can move back. */
function FinishedCopy(props: CopyProps) {
  const t = useT()
  const { project, database, copy, onHide } = props
  const targets = useTargets(project)
  const from = useDataFrom(copy)
  const over = pointServices(database, copy, targets)
  const back = pointServices(copy, database, targets)
  const readers = servicesOf(over)
  if (readers.length > 0)
    return (
      <RestoreRow
        tone="ok"
        title={t("restore.db.done", copy.name)}
        sub={[from, t("restore.stillOriginal", t("common.list", readers))]}
      >
        <OpenDatabase {...props} />
        <MoveServices
          project={project}
          from={database}
          to={copy}
          changes={over}
          label={t("restore.move", readers)}
          primary
        />
      </RestoreRow>
    )
  if (back.length > 0)
    return (
      <RestoreRow
        tone="ok"
        title={t("restore.moved", t("common.list", servicesOf(back)), copy.name)}
        sub={[t("restore.originalKept", database.name)]}
      >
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
  return (
    <RestoreRow tone="ok" title={t("restore.db.done", copy.name)} sub={[from]}>
      <HideButton onHide={onHide} />
      <OpenDatabase {...props} />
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

/** On a restored database's own page: where it came from, and what is left to do. */
export function Restored({ project, database }: { project: string; database: Database }) {
  const all = useQuery(databasesQuery(project)).data?.items ?? []
  const { source } = restoreKin(database, all)
  if (!database.restored) return null
  return (
    <Kin
      project={project}
      here={database}
      other={source}
      otherName={database.restored.from}
      time={database.restored.takenAt}
    />
  )
}

function Kin({
  project,
  here,
  other,
  otherName,
  time,
}: {
  project: string
  here: Database
  other?: Database
  otherName: string
  time?: string | null
}) {
  const t = useT()
  const { locale } = useI18n()
  const planner = usePlanner(project)
  const gate = useGate(project, "changeServices")
  const targets = useTargets(project)
  const changes = other ? pointServices(other, here, targets) : []
  const when = time ? formatTime(time, locale) : "—"
  const services = servicesOf(changes)
  const plan = () =>
    planner.plan({
      title: t("db.restored.pointTitle", here.name),
      changes,
      notes: [t("db.restored.keep", otherName)],
    })
  const status = readerStatus(t, here, otherName, changes.length, services)
  const point =
    here.status.word === "ready" && here.restored?.stage === "restored" && changes.length > 0 ? (
      <GateTip gate={gate}>
        <Button variant="secondary" size="sm" onClick={plan}>
          {t("db.restored.point")}
        </Button>
      </GateTip>
    ) : null
  return (
    <Alert variant="info" role="note">
      <ArrowCounterClockwiseIcon aria-hidden="true" />
      <AlertTitle>{t("db.restored.from", otherName, when)}</AlertTitle>
      <AlertDescription>
        <NextSteps
          project={project}
          here={here.name}
          other={other}
          otherName={otherName}
          status={status}
          point={point}
        />
      </AlertDescription>
      {planner.dialog}
    </Alert>
  )
}

function readerStatus(
  t: ReturnType<typeof useT>,
  here: Database,
  otherName: string,
  readers: number,
  services: string[],
) {
  if (here.restored?.stage === "unknown") return t("restore.db.unknown", here.name)
  if (here.status.word !== "ready" || here.restored?.stage !== "restored")
    return t("db.restored.waiting", here.name)
  if (readers === 0) return t("db.restored.noReaders", otherName)
  return t("db.restored.readers", otherName, t("common.list", services))
}

/** What to do after a restore, in order: point the services, check them, delete the original. */
function NextSteps({
  project,
  here,
  other,
  otherName,
  status,
  point,
}: {
  project: string
  here: string
  other?: Database
  otherName: string
  status: string
  point: ReactNode
}) {
  const t = useT()
  return (
    <ol className="flex list-decimal flex-col gap-1.5 pl-5">
      <li>
        {status}
        {point ? <div className="mt-1.5">{point}</div> : null}
      </li>
      <li>{t("db.restored.check", here)}</li>
      {other ? (
        <li>
          {t("db.restored.remove", otherName)}{" "}
          <Link {...databaseLink(project, other)} className="underline">
            {t("db.restored.open", otherName)}
          </Link>
        </li>
      ) : null}
    </ol>
  )
}
