import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"
import ArchiveIcon from "~icons/ph/archive"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import CaretRightIcon from "~icons/ph/caret-right"
import WarningIcon from "~icons/ph/warning"

import { reading, type Schemas } from "@/api/client"
import { namespaceQuery } from "@/api/queries/projects"
import { volumeRestoresQuery } from "@/api/queries/backups"
import * as zeabur from "@/api/zeabur"
import { CoverageRow, ObjectName, POINTS_SHOWN, PointList, useBackups } from "@/components/backups"
import { OpenComponentButton } from "@/components/component-installs"
import { FormField, NumberInput } from "@/components/form-field"
import { GateTip, useGate } from "@/components/gate"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { type PlanAsk, usePlanner, usePlanStep } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { BackupTimeField, S3Fields } from "@/components/s3-fields"
import { Schedule } from "@/components/schedule"
import { RestoreRows } from "@/components/restore-rows"
import { NotRestorable, RestoreVolumeButton, VolumeRestores } from "@/components/volume-restore"
import { type Translate, useT } from "@/i18n"
import {
  backupUser,
  type BackupUser,
  k8upOf,
  k8upState,
  labelable,
  newVolumeTarget,
  scheduleOf,
  ownSchedule,
  volumeBackupForm,
  volumeTargetProblems,
  type VolumeTarget,
} from "@/model/volume-backups"
import { storedBackups } from "@/model/volume-restores"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"

type ProjectBackups = Schemas.ProjectBackups
type Service = Schemas.Service

const userNote = (t: Translate, user: BackupUser) =>
  user.type === "root"
    ? t("backups.volume.root")
    : user.user == null
      ? t("backups.volume.imageUser")
      : t("backups.volume.user", user.user)

const BACKUP_COMMAND = "https://docs.k8up.io/k8up/2.16/how-tos/application-aware-backups.html"

/** The backups of a service's volumes, with K8up's schedule and on-demand backup per volume. */
export function VolumeBackups({
  project,
  service,
  claims,
  mounts,
}: {
  project: string
  service: Service
  claims: string[]
  /** Each claim's mount, for a new volume like it. */
  mounts?: Record<string, Schemas.Mount>
}) {
  const t = useT()
  const read = reading(useBackups(project))
  if (claims.length === 0 || read.state === "loading") return null
  if (read.state === "failed") return <Problem error={read.error} />
  const { data } = read
  const state = k8upState(data)
  const k8up = k8upOf(data)?.component
  const rows = data.coverage.filter(
    (c) => c.target.kind === "volume" && claims.includes(c.target.name),
  )
  const inProject = rows.filter((r) => r.projectCopy).map((r) => r.target.name)
  return (
    // The service can mount a volume that does not exist: then nothing goes under the title.
    <section
      aria-labelledby="storage-backups"
      className="flex flex-col gap-3 not-has-[li,p]:hidden"
    >
      <h2 id="storage-backups" className="flex items-baseline gap-1.5 text-sm font-medium">
        {t("backups.title")}
      </h2>
      <div className="flex flex-col gap-3">
        <RestoreRows>
          {claims.map((c) => (
            <VolumeRestores key={c} project={project} service={service} claim={c} />
          ))}
        </RestoreRows>
        {rows.length > 0 ? (
          <ul className="flex flex-col">
            {rows.map((c) => (
              <ClaimRow
                key={c.target.name}
                project={project}
                service={service}
                mount={mounts?.[c.target.name]}
                data={data}
                coverage={c}
                installed={state === "installed"}
              />
            ))}
          </ul>
        ) : null}
        {inProject.length > 0 ? (
          <p className="border-t border-rule py-2.5 type-meta text-muted-foreground">
            {t("backups.volume.inProject", t("common.list", inProject))}
          </p>
        ) : null}
        {state === "not-installed" ? (
          <p className="border-t border-rule py-2.5 type-meta text-muted-foreground">
            {t("backups.volume.notInstalled")}
            {k8up ? (
              <>
                {t("common.gap")}
                <OpenComponentButton id={k8up.id} className="text-foreground hover:underline">
                  {t("backups.volume.openK8up")}
                </OpenComponentButton>
              </>
            ) : null}
          </p>
        ) : state === "refused" ? (
          <p className="border-t border-rule py-2.5 type-meta text-muted-foreground">
            {t("backups.refused", "k8up")}
          </p>
        ) : null}
      </div>
    </section>
  )
}

/** Plans the changes the server builds. */
type Ask = (request: Promise<Schemas.Draft>, plan: Omit<PlanAsk, "changes">) => void

function ClaimRow({
  project,
  service,
  mount,
  data,
  coverage,
  installed,
}: {
  project: string
  service: Service
  mount?: Schemas.Mount
  data: ProjectBackups
  coverage: Schemas.BackupCoverage
  installed: boolean
}) {
  const t = useT()
  const claim = coverage.target.name
  const schedule = scheduleOf(data, claim)
  const from = data.keysFrom[`${claim}-backup`]
  const planner = usePlanner(project)
  const [failure, setFailure] = useState<unknown>(undefined)
  const ask: Ask = (request, plan) => {
    setFailure(undefined)
    void request.then(({ changes }) => planner.plan({ ...plan, changes })).catch(setFailure)
  }
  const keeps = Object.entries(schedule?.retention ?? {})
    .filter(([, n]) => n > 0)
    .map(([period, n]) => t(`backups.volume.keep.${period}` as "backups.volume.keep.last", n))
  const detail = schedule ? (
    <>
      <Schedule cron={schedule.cron} />
      {keeps.length > 0
        ? `${t("common.sep")}${t("backups.volume.keeps", t("common.list", keeps))}`
        : ""}
    </>
  ) : undefined
  const restore = (
    <RestoreVolumeButton project={project} service={service} claim={claim} mount={mount} />
  )
  const action = schedule ? (
    <ScheduleActions project={project} claim={claim} schedule={schedule} ask={ask}>
      {restore}
    </ScheduleActions>
  ) : installed ? (
    <span className="flex flex-wrap items-center gap-1.5">
      {restore}
      <SetUpBackups project={project} claim={claim} user={backupUser(service)} />
    </span>
  ) : null
  return (
    <>
      <CoverageRow coverage={coverage} detail={detail} action={action} />
      {failure ? <Problem error={failure} /> : null}
      <StoredNotes project={project} claim={claim} />
      <PointList points={coverage.points.slice(0, POINTS_SHOWN)} />
      {schedule ? <ScheduleSettings schedule={schedule} from={from} /> : null}
      {planner.dialog}
    </>
  )
}

function StoredNotes({ project, claim }: { project: string; claim: string }) {
  const read = useQuery(volumeRestoresQuery(project, claim)).data
  return (
    <div className="flex flex-col gap-1 pb-2 pl-3 empty:hidden">
      <NotRestorable stored={read && storedBackups(read)} />
    </div>
  )
}

function ScheduleActions({
  project,
  claim,
  schedule,
  ask,
  children,
}: {
  project: string
  claim: string
  schedule: Schemas.BackupSchedule
  ask: Ask
  /** Shown first. */
  children: ReactNode
}) {
  const t = useT()
  const gate = useGate(project, "backUpVolumes")
  return (
    <span className="flex items-center gap-1.5">
      {children}
      {schedule.error ? null : (
        <GateTip gate={gate}>
          <Button
            variant="outline"
            size="xs"
            onClick={() =>
              ask(zeabur.planVolumeBackupNow(project, claim), {
                title: t("backups.volume.planNow", claim),
              })
            }
          >
            <ArchiveIcon aria-hidden="true" data-icon="inline-start" />
            {t("db.backup.now")}
          </Button>
        </GateTip>
      )}
      {ownSchedule(schedule, claim) ? (
        <GateTip gate={gate}>
          <Button
            variant="ghost"
            size="xs"
            onClick={() =>
              ask(zeabur.planStopVolumeBackups(project, claim), {
                title: t("backups.volume.planStop", claim),
                summary: {
                  lines: [t("backups.volume.stopSaid", claim)],
                  action: t("backups.volume.stop"),
                },
              })
            }
          >
            {t("backups.volume.stop")}
          </Button>
        </GateTip>
      ) : null}
    </span>
  )
}

function SetUpBackups({
  project,
  claim,
  user,
}: {
  project: string
  claim: string
  user: BackupUser
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const gate = useGate(project, "backUpVolumes")
  if (!labelable(claim))
    return (
      <span className="w-full type-meta text-muted-foreground">{t("backups.volume.long")}</span>
    )
  return (
    <>
      <GateTip gate={gate}>
        <Button variant="outline" size="xs" onClick={() => setOpen(true)}>
          <ArchiveIcon aria-hidden="true" data-icon="inline-start" />
          {t("backups.volume.set")}
        </Button>
      </GateTip>
      {open ? (
        <ScheduleDrawer
          project={project}
          claim={claim}
          user={user}
          onClose={() => setOpen(false)}
        />
      ) : null}
    </>
  )
}

/** Sets up the backups of one volume. */
export function ScheduleDrawer({
  project,
  claim,
  user,
  onClose,
  onSecurity,
}: {
  project: string
  claim: string
  user: BackupUser
  onClose: () => void
  /** Where the security profile is set, from a page without it. */
  onSecurity?: () => void
}) {
  const t = useT()
  const [target, setTarget] = useState<VolumeTarget>(newVolumeTarget)
  const [tried, setTried] = useState(false)
  const [failure, setFailure] = useState<unknown>(undefined)
  const step = usePlanStep(project, onClose)
  const enforced = useQuery(namespaceQuery(project)).data?.podSecurity
  const refused = user.type === "root" && enforced === "restricted"
  const problems = volumeTargetProblems(target)
  const set = (patch: Partial<VolumeTarget>) => setTarget((v) => ({ ...v, ...patch }))
  const errors = (problem: (typeof problems)[number]) =>
    tried && problems.includes(problem)
      ? [t(problem === "keep" ? "backups.volume.problem.keep" : `db.backup.problem.${problem}`)]
      : []
  const review = (yaml?: boolean) => {
    setTried(true)
    if (refused || problems.length > 0) return
    const notes = [t("backups.volume.password", `${claim}-backup`), userNote(t, user)]
    setFailure(undefined)
    void zeabur
      .planVolumeBackups(project, claim, volumeBackupForm(target, user))
      .then(({ changes }) => step.plan({ title: t("db.backup.plan", claim), changes, notes, yaml }))
      .catch(setFailure)
  }
  const count = (key: "keepLast" | "keepDays" | "keepWeekly", label: string) => (
    <FormField label={label} errors={key === "keepDays" ? errors("keep") : []}>
      <NumberInput size="sm" value={target[key]} onValue={(value) => set({ [key]: value })} />
    </FormField>
  )
  return (
    <PlanDrawer
      step={step}
      onClose={onClose}
      title={t("db.backup.plan", claim)}
      description={t("backups.volume.body")}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={review}
          yaml
          disabled={refused}
          label={t("db.backup.setUp")}
        />
      }
    >
      <ReviewForm onReview={review}>
        {refused ? (
          <Alert variant="warn">
            <WarningIcon aria-hidden="true" />
            <AlertDescription>
              {t("backups.volume.restricted")}
              {t("common.gap")}
              <a
                href="#security"
                onClick={(event) => {
                  event.preventDefault()
                  onClose()
                  if (onSecurity) return onSecurity()
                  document.getElementById("security")?.scrollIntoView({ block: "start" })
                  history.replaceState(history.state, "", "#security")
                }}
                className="text-foreground hover:underline"
              >
                {t("backups.volume.openSecurity")}
              </a>
            </AlertDescription>
          </Alert>
        ) : (
          <p className="type-meta text-muted-foreground">{userNote(t, user)}</p>
        )}
        <p className="type-meta text-muted-foreground">
          {t("backups.volume.liveFiles")}
          {t("common.gap")}
          <a
            href={BACKUP_COMMAND}
            target="_blank"
            rel="noreferrer"
            className="inline-flex items-center gap-1 text-foreground hover:underline"
          >
            <span translate="no">k8up.io/backupcommand</span>
            <ArrowSquareOutIcon aria-hidden="true" className="size-3" />
          </a>
        </p>
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <BackupTimeField value={target.time} onChange={(time) => set({ time })} />
          {count("keepDays", t("backups.volume.keepDaily"))}
          {count("keepWeekly", t("backups.volume.keepWeekly"))}
          {count("keepLast", t("backups.volume.keepLast"))}
        </div>
        <S3Fields
          target={target}
          set={set}
          errors={errors}
          folder={`${project}/${claim}`}
          folderHint={t("backups.volume.folderHint", `${project}/${claim}`)}
        />
        {failure ? <Problem error={failure} /> : null}
      </ReviewForm>
    </PlanDrawer>
  )
}

/** Where the schedule keeps the backups and what runs them, one disclosure away. */
function ScheduleSettings({ schedule, from }: { schedule: Schemas.BackupSchedule; from?: string }) {
  const t = useT()
  return (
    <Collapsible className="ml-3">
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {t("backups.settings")}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <ul className="flex flex-col gap-1 py-1.5 type-meta">
          <li className="flex gap-4">
            <span className="text-muted-foreground">{t("backups.settings.object")}</span>
            <span className="min-w-0 truncate type-mono" translate="no">
              <ObjectName link={schedule.object}>{schedule.name}</ObjectName>
            </span>
          </li>
          <li className="flex gap-4">
            <span className="text-muted-foreground">{t("backups.settings.provider")}</span>
            <span translate="no">{schedule.provider}</span>
          </li>
          {from ? (
            <li className="flex gap-4">
              <span className="text-muted-foreground">{t("backups.settings.keys")}</span>
              <span>{t("s3d.from", from)}</span>
            </li>
          ) : null}
        </ul>
      </CollapsibleContent>
    </Collapsible>
  )
}
