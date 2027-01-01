// Cluster → Backups: is every project's data safe, and what to do now. One cause first, then each
// project with its restore, what a restore left to do, the settings and one history. Without
// Velero, one form turns backups on.
import { useQuery, type UseQueryResult } from "@tanstack/react-query"
import { useNavigate } from "@tanstack/react-router"
import { useEffect, useRef, useState } from "react"

import { isStatus, toProblem, type Schemas, isUnread } from "@/api/client"
import {
  backupProjectsQuery,
  clusterBackupsQuery,
  deletedBackupProjectsQuery,
} from "@/api/queries/backups"
import { useOpenComponent } from "@/components/component-installs"
import { gateOf, type Gate } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { RefusedKinds, Unusable } from "@/components/refused"
import { useT, type Translate } from "@/i18n"
import { isNotInstalled, isRefused } from "@/lib/status"
import {
  causeOf,
  projectRows,
  type Cause,
  type ProjectRow,
  type NextStep,
} from "@/model/cluster-backup-page"
import {
  providerOf,
  scheduleForm,
  scheduleRequest,
  unreadableObjects,
} from "@/model/cluster-backups"
import { CauseCard } from "@/routes/cluster/backup-cause"
import { History } from "@/routes/cluster/backup-history"
import { PlanDialog, type OnPlan, type Planning } from "@/routes/cluster/backup-plan"
import { ProjectList } from "@/routes/cluster/backup-project-list"
import { RestoreDrawer, type RestoreStart } from "@/routes/cluster/backup-restore"
import { ProjectRestores } from "@/routes/cluster/backup-restore-rows"
import { Settings, type Editing } from "@/routes/cluster/backup-settings"
import { TurnOn } from "@/routes/cluster/backup-setup"
import { ClusterFrame } from "@/routes/cluster/frame"
import { Forbidden } from "@/components/cluster-forbidden"
import { S3Destinations } from "@/routes/cluster/s3-destinations"

type Data = Schemas.ClusterBackups

export function BackupsPage() {
  const backups = useQuery(clusterBackupsQuery)
  return (
    <ClusterFrame tab="backups">
      <BackupsBody backups={backups} />
      {isUnread(backups) || refusedRead(backups) || isNotInstalled(backups.data?.error) ? (
        <S3Destinations />
      ) : null}
    </ClusterFrame>
  )
}

const refusedRead = (backups: UseQueryResult<Data>) =>
  isRefused(backups.data?.error) || (isUnread(backups) && isStatus(backups.error, 403))

function BackupsBody({ backups }: { backups: UseQueryResult<Data> }) {
  const t = useT()
  const data = backups.data
  if (refusedRead(backups))
    return (
      <Forbidden
        error={backups.error ?? undefined}
        what={t("clusterBackups.what")}
        role="backups"
        page
      />
    )
  if (backups.isPending) return <LoadingRows label={t("cluster.backups")} rows={4} />
  if (isUnread(backups)) return <Problem error={backups.error} />
  return data ? <Body data={data} /> : null
}

/** The projects and the deleted ones, and what of them could not be read. */
function useProjects(installed: boolean, restores: Data["restores"]) {
  const live = useQuery(backupProjectsQuery)
  const deleted = useQuery({ ...deletedBackupProjectsQuery, enabled: installed })
  // A restore can create a project after the first read following Apply.
  const previous = useRef(restores)
  const { refetch } = live
  useEffect(() => {
    const before = previous.current
    previous.current = restores
    if (
      before !== restores &&
      "items" in before &&
      "items" in restores &&
      before.items.some(
        (r) =>
          r.outcome === "running" &&
          !restores.items.some((next) => next.name === r.name && next.outcome === "running"),
      )
    )
      void refetch({ cancelRefetch: false })
  }, [restores, refetch])
  return {
    live,
    deleted,
    rows: projectRows(live.data?.items ?? [], deleted.data?.items ?? []),
  }
}

/** Turning on backups goes on after the page's own reads change: Velero installs, then the
 * location is set, then the schedule. */
function useTurnOn(installed: boolean, plan: (planning: Planning) => void) {
  const t = useT()
  const [waiting, setWaiting] = useState<Schemas.BackupsPlanRequest>()
  const schedule = () =>
    plan({
      request: scheduleRequest(scheduleForm(undefined), undefined),
      title: t("clusterBackups.plan.schedule"),
    })
  const location = (request: Schemas.BackupsPlanRequest) =>
    plan({ request, title: t("clusterBackups.plan.location"), applied: schedule })
  if (installed && waiting) {
    setWaiting(undefined)
    location(waiting)
  }
  return setWaiting
}

function Body({ data }: { data: Data }) {
  const installed = !isNotInstalled(data.error)
  const [plan, setPlan] = useState<Planning>()
  const [restore, setRestore] = useState<RestoreStart>()
  const open: OnPlan = (request, title, action) => setPlan({ request, title, action })
  const gate = gateOf("changeBackups", data.canChange, "cluster")
  const restoreGate = gateOf("restoreBackups", data.canRestore, "cluster")
  const projects = useProjects(installed, data.restores)
  const turnOn = useTurnOn(installed, setPlan)
  return (
    <>
      {installed ? (
        <Installed
          data={data}
          projects={projects}
          gate={gate}
          restoreGate={restoreGate}
          onPlan={open}
          onRestore={setRestore}
        />
      ) : (
        <NotInstalled data={data} projects={projects} gate={gate} onTurnOn={turnOn} />
      )}
      {restore ? (
        <RestoreDrawer
          rows={projects.rows}
          start={restore}
          onPlan={open}
          onClose={() => setRestore(undefined)}
        />
      ) : null}
      {plan ? (
        <PlanDialog
          {...plan}
          action={plan.action ?? undefined}
          key={JSON.stringify(plan.request)}
          onClose={() => setPlan(undefined)}
        />
      ) : null}
    </>
  )
}

type Projects = ReturnType<typeof useProjects>

function NotInstalled({
  data,
  projects,
  gate,
  onTurnOn,
}: {
  data: Data
  projects: Projects
  gate: Gate
  onTurnOn: (location: Schemas.BackupsPlanRequest) => void
}) {
  const open = useOpenComponent()
  const velero = providerOf(data.providers, "velero")?.component?.id
  const { live, rows } = projects
  const known = rows.filter((row) => row.failing.length > 0 || row.unread)
  return (
    <>
      <TurnOn
        velero={velero}
        gate={gate}
        onTurnOn={(location) => {
          if (!velero) return
          onTurnOn(location)
          open(velero)
        }}
      />
      {isUnread(live) ? <Problem error={live.error} /> : null}
      {known.length > 0 ? (
        <ProjectList rows={known} stopped={false} gate={gate} onRestore={() => {}} />
      ) : null}
    </>
  )
}

/** Takes the person to what the cause's one button does. */
function useStep(data: Data, cause: Cause, onPlan: OnPlan, onEdit: (editing: Editing) => void) {
  const t = useT()
  const open = useOpenComponent()
  const navigate = useNavigate()
  const velero = providerOf(data.providers, "velero")?.component?.id
  const steps: Record<NextStep, () => void> = {
    updateKeys: () => onEdit("location"),
    checkLocation: () => onEdit("location"),
    addLocation: () => onEdit("location"),
    addSchedule: () => onEdit("schedule"),
    resume: () => onPlan({ op: "pause", paused: false }, t("clusterBackups.plan.resume")),
    backupNow: () =>
      onPlan({ op: "backupNow" }, t("clusterBackups.plan.now"), t("clusterBackups.now")),
    openVelero: () => {
      if (velero) open(velero)
    },
    details: () => document.getElementById("backup-history")?.scrollIntoView({ block: "start" }),
    openProject: () =>
      void navigate({ to: "/projects/$project", params: { project: cause.projects[0] ?? "" } }),
  }
  return (step: NextStep) => steps[step]()
}

function Installed({
  data,
  projects,
  gate,
  restoreGate,
  onPlan,
  onRestore,
}: {
  data: Data
  projects: Projects
  gate: Gate
  restoreGate: Gate
  onPlan: OnPlan
  onRestore: (start: RestoreStart) => void
}) {
  const t = useT()
  const [editing, setEditing] = useState<Editing>()
  const cause = causeOf(
    data,
    projects.rows,
    projects.live.isSuccess,
    projects.deleted.data?.otherKey,
  )
  const step = useStep(data, cause, onPlan, setEditing)
  const denied = [gate, restoreGate].flatMap((g) => (g.open ? [] : [t(`gate.action.${g.action}`)]))
  const unreadable = unreadableObjects(data)
  const stopped = !["ok", "running", "waiting", "data", "unknown", "otherKey", "unread"].includes(
    cause.kind,
  )
  return (
    <>
      {cause.kind === "unknown" && projects.live.isPending ? (
        <LoadingRows label={t("cluster.backups")} rows={1} />
      ) : (
        <CauseCard cause={cause} data={data} gate={gate} onStep={step}>
          {unreadable.length > 0 ? (
            <p className="type-meta text-secondary" translate="no">
              {t("clusterBackups.unreadable", unreadable.map((o) => o.name).join(", "))}
            </p>
          ) : null}
          <RefusedKinds errors={data.errors} />
          <Unusable errors={data.errors} />
        </CauseCard>
      )}
      {denied.length > 0 ? (
        <p className="type-meta text-secondary">{t("gate.askCluster", t("common.list", denied))}</p>
      ) : null}
      <ProjectRestores data={data} gate={restoreGate} onPlan={onPlan} />
      <ProjectsSection
        projects={projects}
        stopped={stopped}
        gate={restoreGate}
        onRestore={(row) => onRestore({ project: row.project })}
      />
      <Settings
        data={data}
        gate={gate}
        editing={editing}
        onEdit={setEditing}
        onPlan={onPlan}
        runNow={!["ok", "waiting"].includes(cause.kind)}
      />
      <div id="backup-history">
        <History data={data} gate={restoreGate} onRestore={(backup) => onRestore({ backup })} />
      </div>
    </>
  )
}

function ProjectsSection({
  projects,
  stopped,
  gate,
  onRestore,
}: {
  projects: Projects
  stopped: boolean
  gate: Gate
  onRestore: (row: ProjectRow) => void
}) {
  const t = useT()
  const { live, deleted, rows } = projects
  if (live.isPending) return <LoadingRows label={t("clusterBackups.table.title")} rows={3} />
  if (isUnread(live)) return <Problem error={live.error} />
  return (
    <ProjectList rows={rows} stopped={stopped} gate={gate} onRestore={onRestore}>
      <DeletedNote deleted={deleted} />
    </ProjectList>
  )
}

/** Which backups were not searched for deleted projects. */
const notSearched = (t: Translate, { otherKey, total, searched }: Schemas.DeletedProjects) => [
  ...(otherKey ? [t("clusterBackups.table.otherKey")] : []),
  ...(total > searched ? [t("clusterBackups.table.searched", searched, total)] : []),
]

/** Whether every deleted project was looked for. */
function DeletedNote({ deleted }: { deleted: Projects["deleted"] }) {
  const t = useT()
  const data = deleted.data
  const notes = [
    deleted.fetchStatus === "fetching" && !data
      ? t("clusterBackups.table.findingDeleted")
      : undefined,
    deleted.isError
      ? t("clusterBackups.table.deletedUnread", toProblem(deleted.error).detail)
      : undefined,
    ...(data?.errors ?? []).map((e) => t("clusterBackups.table.deletedUnread", e.message ?? "")),
    ...(data ? notSearched(t, data) : []),
  ].filter((note) => note !== undefined)
  return notes.map((note) => (
    <p key={note} className="type-meta text-secondary">
      {note}
    </p>
  ))
}
