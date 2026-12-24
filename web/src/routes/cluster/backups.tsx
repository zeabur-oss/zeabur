// Cluster → Backups: Velero's backups of every object and the files in volumes, and restoring
// one into the namespaces it holds.
import { useMutation, useQuery, type UseQueryResult } from "@tanstack/react-query"
import { useId, useState } from "react"
import DownloadSimpleIcon from "~icons/ph/download-simple"
import WarningIcon from "~icons/ph/warning"

import { isStatus, type Schemas } from "@/api/client"
import {
  applyClusterBackups,
  clusterBackupsQuery,
  clusterBackupsPlanQuery,
  projectsQuery,
  refresh as refreshQuery,
} from "@/api/queries"
import { Ago } from "@/components/bits"
import { ObjectName } from "@/components/backups"
import { OpenComponentButton } from "@/components/component-installs"
import { FormField, NumberInput } from "@/components/form-field"
import { ClusterWriteLines, PlanDiffs, PlanFrame, writeAction } from "@/components/cluster-plan"
import { GateTip, gateOf } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { RefusedKinds, UnreadList } from "@/components/refused"
import { BackupTimeField, DestinationPicker } from "@/components/s3-fields"
import { Schedule } from "@/components/schedule"
import { Fact, Facts, FoldedRows, Sheet } from "@/components/section"
import { StatusDot, StatusPill } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { type BackupTime, backupTimeOf, DEFAULT_TIME } from "@/lib/backup-time"
import { formatDate } from "@/lib/format"
import { useQuantityFormat } from "@/lib/quantity"
import { cn } from "@/lib/utils"
import {
  insideCluster,
  lastGood,
  locationForm,
  locationProblems,
  pickLocation,
  locationRequest,
  locationSetup,
  mainLocation,
  mainSchedule,
  otherSchedules,
  scheduleLocation,
  scheduleSetup,
  backupDownloadUrl,
  locationBadge,
  outcomeHealth,
  scheduleForm,
  scheduleProblems,
  scheduleRequest,
  takenAt,
  unreadableObjects,
  providerOf,
  type LocationForm,
  type LocationProblem,
  type ScheduleForm,
  type ScheduleProblem,
  writeThing,
} from "@/model/cluster-backups"
import { restoreEntry } from "@/model/restore-copy"
import type { Gate } from "@/components/gate"
import {
  AttachFacts,
  CopyFacts,
  MoveFacts,
  RestoreForm,
  RestoreList,
} from "@/routes/cluster/backup-restore"
import { BackupCoverage } from "@/routes/cluster/backup-coverage"
import { BackupTargets } from "@/routes/cluster/backup-targets"
import { ClusterFrame } from "@/routes/cluster/frame"
import { Forbidden } from "@/routes/cluster/forbidden"
import { CaField, S3DestinationsSection } from "@/routes/cluster/s3-destinations"
import { FormButtons, Section } from "@/routes/cluster/section"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Label } from "@zeabur-oss/design-system/components/label"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"
import { Select } from "@zeabur-oss/design-system/components/select"
import {
  isNotInstalled,
  isRefused,
  listItems,
  reasonOf,
  unreadError,
  type Listed,
} from "@/lib/status"

type Data = Schemas.ClusterBackups
type Request = Schemas.BackupsPlanRequest
type OnPlan = (request: Request, title: string, action?: string) => void

const refresh = () => {
  void refreshQuery(clusterBackupsQuery)
}

export function BackupsPage() {
  const backups = useQuery(clusterBackupsQuery)
  return (
    <ClusterFrame tab="backups">
      <BackupsBody backups={backups} />
      {backups.data && !backups.data.error ? null : <S3DestinationsSection />}
    </ClusterFrame>
  )
}

const refusedRead = (backups: UseQueryResult<Data>) =>
  isRefused(backups.data?.error) || (backups.isError && isStatus(backups.error, 403))

function BackupsBody({ backups }: { backups: UseQueryResult<Data> }) {
  const t = useT()
  const data = backups.data
  if (refusedRead(backups))
    return (
      <Forbidden
        error={backups.error ?? undefined}
        what={t("clusterBackups.what")}
        role="backups"
      />
    )
  if (backups.isPending) return <LoadingRows label={t("cluster.backups")} rows={4} />
  if (backups.isError) return <Problem error={backups.error} />
  if (data && isNotInstalled(data.error)) return <NotInstalled data={data} />
  return data ? <Installed data={data} /> : null
}

function NotInstalled({ data }: { data: Schemas.ClusterBackups }) {
  const t = useT()
  const velero = providerOf(data.providers, "velero")?.component
  return (
    <>
      <Empty variant="outline">
        <EmptyHeader>
          <EmptyMedia>
            <Illustration kind="empty" seed="backups" />
          </EmptyMedia>
          <EmptyTitle>{t("clusterBackups.notInstalled")}</EmptyTitle>
          <EmptyDescription>{t("clusterBackups.notInstalledBody")}</EmptyDescription>
        </EmptyHeader>
        {velero ? (
          <EmptyContent>
            <OpenComponentButton id={velero.id} className={buttonVariants({ size: "sm" })}>
              {t("clusterBackups.install")}
            </OpenComponentButton>
          </EmptyContent>
        ) : null}
      </Empty>
      <BackupTargets />
      <BackupCoverage data={data} />
    </>
  )
}

const isSetUp = (data: Data) => locationSetup(data) === "set" && scheduleSetup(data) === "set"

/** How the backups went and what can be restored; then how they are set up, which comes first
 * while there is nothing to restore yet. */
function Installed({ data }: { data: Data }) {
  const gate = gateOf("changeBackups", data.canChange, "cluster")
  const restoreGate = gateOf("restoreBackups", data.canRestore, "cluster")
  const [plan, setPlan] = useState<{ request: Request; title: string; action?: string }>()
  const open = (request: Request, title: string, action?: string) =>
    setPlan({ request, title, action })
  const history = (
    <>
      <BackupList data={data} gate={restoreGate} onPlan={open} />
      <RestoreList restores={data.restores} gate={restoreGate} onPlan={open} />
    </>
  )
  const schedule = <ScheduleSection data={data} gate={gate} onPlan={open} />
  const needsLocation = locationSetup(data) === "none"
  const needsSetup = needsLocation || missingSchedule(data) === "noSchedule"
  const setup = (
    <>
      {needsLocation ? null : schedule}
      <LocationSection data={data} gate={gate} onPlan={open} />
      {/* A schedule needs a location first. */}
      {needsLocation ? schedule : null}
      <S3DestinationsSection />
      <BackupCoverage data={data} />
    </>
  )
  return (
    <>
      <Verdict data={data} gate={gate} onPlan={open} />
      {data.serverAvailable ? null : <ServerDown />}
      <BackupTargets />
      {needsSetup ? (
        <>
          {setup}
          {history}
        </>
      ) : (
        <>
          {history}
          {setup}
        </>
      )}
      {plan ? (
        <PlanDialog
          request={plan.request}
          title={plan.title}
          action={plan.action}
          onPlan={open}
          onClose={() => setPlan(undefined)}
        />
      ) : null}
    </>
  )
}

function ServerDown() {
  const t = useT()
  return (
    <Alert variant="warn">
      <WarningIcon aria-hidden="true" />
      <AlertDescription>{t("clusterBackups.serverDown")}</AlertDescription>
    </Alert>
  )
}

function Verdict({ data, gate, onPlan }: { data: Data; gate: Gate; onPlan: OnPlan }) {
  const t = useT()
  const good = lastGood(listItems(data.backups) ?? [])
  const unreadable = unreadableObjects(data)
  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <p className="flex items-center gap-2 type-body font-medium text-main" role="status">
            <StatusDot health={data.verdict.health} />
            {t(`clusterBackups.verdict.${data.verdict.state as "ok"}`)}
          </p>
          {good ? (
            <p className="pl-4 type-meta text-muted-foreground">
              {t("clusterBackups.lastGood")} <Ago iso={takenAt(good)} />
            </p>
          ) : null}
          {unreadable.length > 0 ? (
            <p className="pl-4 type-meta text-muted-foreground" translate="no">
              {t("clusterBackups.unreadable", unreadable.map((o) => o.name).join(", "))}
            </p>
          ) : null}
        </div>
        {isSetUp(data) ? (
          <GateTip gate={gate}>
            <Button
              size="sm"
              variant="outline"
              onClick={() =>
                onPlan({ op: "backupNow" }, t("clusterBackups.plan.now"), t("clusterBackups.now"))
              }
            >
              {t("clusterBackups.now")}
            </Button>
          </GateTip>
        ) : null}
      </div>
      <RefusedKinds errors={data.errors} />
    </div>
  )
}

/** Why the page's own object is not shown: its list was not read, or `note`. */
function NotShown({ list, note }: { list: Listed<unknown>; note: string }) {
  const unread = unreadError(list)
  if (unread) return <UnreadList error={unread} />
  return <p className="type-meta text-muted-foreground">{note}</p>
}

function LocationSection({ data, gate, onPlan }: { data: Data; gate: Gate; onPlan: OnPlan }) {
  const t = useT()
  const location = mainLocation(data)
  const [editing, setEditing] = useState(false)
  const setup = locationSetup(data)
  const form = editing || setup === "none"
  return (
    <Section
      id="backup-location"
      title={t("clusterBackups.location")}
      action={
        location && !editing ? (
          <GateTip gate={gate}>
            <Button size="xs" variant="outline" onClick={() => setEditing(true)}>
              {t("clusterBackups.edit")}
            </Button>
          </GateTip>
        ) : null
      }
    >
      {listItems(data.locations)
        ?.filter((l) => l.error)
        .map((l) => (
          <p key={l.name} className="type-meta" translate="no">
            <span className="type-mono text-foreground">{l.name}</span>{" "}
            <span className="text-fail-strong">{l.error && reasonOf(l.error)}</span>
          </p>
        ))}
      {setup === "unread" ? (
        <NotShown list={data.locations} note={t("clusterBackups.locationUnread")} />
      ) : null}
      {location && !editing ? <LocationView location={location} keysFrom={data.keysFrom} /> : null}
      {form ? (
        <LocationEditor
          editing={location !== undefined}
          initial={locationForm(location)}
          gate={gate}
          onCancel={location ? () => setEditing(false) : undefined}
          onReview={(request) => {
            setEditing(false)
            onPlan(request, t("clusterBackups.plan.location"))
          }}
        />
      ) : null}
    </Section>
  )
}

function LocationView({
  location,
  keysFrom,
}: {
  location: Schemas.VeleroLocation
  keysFrom?: string | null
}) {
  const t = useT()
  return (
    <>
      <Sheet>
        <Facts>
          <Fact label={t("clusterBackups.bucket")}>
            <span className="min-w-0 truncate type-mono" translate="no">
              {location.prefix ? `${location.bucket}/${location.prefix}` : location.bucket}
            </span>
          </Fact>
          <Fact label={t("clusterBackups.endpoint")}>
            <span className="min-w-0 truncate type-mono" translate="no">
              {location.endpoint ?? t("clusterBackups.awsS3")}
            </span>
            {location.region ? (
              <span className="type-meta text-muted-foreground" translate="no">
                {location.region}
              </span>
            ) : null}
          </Fact>
          <Fact label={t("clusterBackups.status")}>
            <LocationState location={location} />
            {location.lastValidatedAt ? (
              <span className="type-meta text-muted-foreground">
                {t("clusterBackups.checked")} <Ago iso={location.lastValidatedAt} />
              </span>
            ) : null}
          </Fact>
          <CaFrom name={location.caCertRef} />
          <KeysFrom name={keysFrom} />
        </Facts>
      </Sheet>
      <LocationNotes location={location} />
    </>
  )
}

function LocationState({ location }: { location: Schemas.VeleroLocation }) {
  const t = useT()
  const badge = locationBadge(t, location)
  return (
    <StatusPill health={badge.health} size="sm">
      {badge.label}
    </StatusPill>
  )
}

function CaFrom({ name }: { name?: string | null }) {
  const t = useT()
  if (!name) return null
  return (
    <Fact label={t("s3d.caCert")}>
      <span className="min-w-0 truncate type-mono" translate="no">
        {name}
      </span>
    </Fact>
  )
}

function LocationProblem({ location }: { location: Schemas.VeleroLocation }) {
  const t = useT()
  if (location.phase !== "Unavailable" || !location.problem) return null
  return (
    <p className="type-meta text-muted-foreground">
      {t(`clusterBackups.locationProblem.${location.problem}`)}
    </p>
  )
}

/** Why Velero cannot reach the location, and a store inside the cluster. */
function LocationNotes({ location }: { location: Schemas.VeleroLocation }) {
  return (
    <>
      <LocationProblem location={location} />
      {location.endpoint && insideCluster(location.endpoint) ? <InsideWarning /> : null}
    </>
  )
}

/** The location a schedule's backups go to, and whether Velero can reach it now. */
function ScheduleDestination({ data, schedule }: { data: Data; schedule: Schemas.VeleroSchedule }) {
  const t = useT()
  const location = scheduleLocation(data, schedule)
  if (!location && schedule.locationErrors?.length)
    return (
      <span className="type-meta text-muted-foreground">{t("clusterBackups.locationUnread")}</span>
    )
  if (!schedule.location)
    return <span className="type-meta text-fail-strong">{t("clusterBackups.noDefault")}</span>
  return (
    <>
      <span className="type-mono text-foreground" translate="no">
        {schedule.location}
      </span>
      {location ? (
        <>
          <LocationState location={location} />
          <LocationProblem location={location} />
        </>
      ) : (
        <span className="type-meta text-fail-strong">{t("clusterBackups.locationGone")}</span>
      )}
    </>
  )
}

function KeysFrom({ name }: { name?: string | null }) {
  const t = useT()
  if (!name) return null
  return (
    <Fact label={t("clusterBackups.kube.keys")}>
      <span className="type-meta text-muted-foreground">{t("s3d.from", name)}</span>
    </Fact>
  )
}

function InsideWarning() {
  const t = useT()
  return (
    <Alert variant="warn">
      <WarningIcon aria-hidden="true" />
      <AlertDescription>{t("clusterBackups.inside")}</AlertDescription>
    </Alert>
  )
}

const formBox = "flex flex-col gap-4 rounded-xl border border-main bg-card p-5"

function LocationKeys({
  form,
  set,
  hint,
  errors,
}: {
  form: LocationForm
  set: (patch: Partial<LocationForm>) => void
  hint?: string
  errors: string[]
}) {
  const t = useT()
  const key = (field: "accessKeyId" | "secretAccessKey") => ({
    size: "sm" as const,
    mono: true,
    value: form[field],
    onChange: (event: { target: { value: string } }) => set({ [field]: event.target.value }),
  })
  return (
    <>
      <FormField label={t("clusterBackups.accessKey")} hint={hint} errors={errors}>
        <Input {...key("accessKeyId")} autoComplete="off" spellCheck={false} />
      </FormField>
      <FormField label={t("clusterBackups.secretKey")}>
        <Input {...key("secretAccessKey")} type="password" autoComplete="new-password" />
      </FormField>
    </>
  )
}

function LocationEditor({
  editing,
  initial,
  gate,
  onCancel,
  onReview,
}: {
  editing: boolean
  initial: LocationForm
  gate: Gate
  onCancel?: () => void
  onReview: (request: Request) => void
}) {
  const t = useT()
  const { form, set, setTried, problems, error } = useCheckedForm(initial, (f) =>
    locationProblems(f, editing),
  )
  const text = (field: keyof LocationForm, placeholder?: string) => ({
    size: "sm" as const,
    mono: true,
    value: form[field],
    placeholder,
    autoComplete: "off",
    spellCheck: false,
    onChange: (event: { target: { value: string } }) => set({ [field]: event.target.value }),
  })
  return (
    <form
      className={formBox}
      onSubmit={(event) => {
        event.preventDefault()
        setTried(true)
        if (problems.length === 0) onReview(locationRequest(form))
      }}
    >
      <p className="type-meta text-muted-foreground">{t("clusterBackups.outside")}</p>
      <DestinationPicker
        value={form.destination}
        blank={!editing && !form.endpoint && !form.bucket && !form.accessKeyId}
        onPick={(d) => set(pickLocation(d))}
      />
      <FormField
        label={t("clusterBackups.endpoint")}
        hint={t("clusterBackups.endpointHint")}
        errors={error("endpoint")}
      >
        <Input {...text("endpoint", "https://<account>.r2.cloudflarestorage.com")} />
      </FormField>
      {insideCluster(form.endpoint) ? <InsideWarning /> : null}
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <FormField label={t("clusterBackups.bucket")} errors={error("bucket")}>
          <Input {...text("bucket")} />
        </FormField>
        <FormField
          label={t("clusterBackups.folder")}
          hint={t("clusterBackups.folderHint")}
          errors={error("prefix")}
        >
          <Input {...text("prefix", "zeabur")} />
        </FormField>
        {form.destination === undefined ? (
          <LocationKeys
            form={form}
            set={set}
            hint={editing ? t("clusterBackups.keepKeys") : undefined}
            errors={[...error("keys"), ...error("bothKeys")]}
          />
        ) : null}
        <FormField label={t("clusterBackups.region")} hint={t("clusterBackups.regionHint")}>
          <Input {...text("region", "us-east-1")} />
        </FormField>
      </div>
      {form.destination === undefined ? (
        <CaField
          value={form.caCert}
          hint={editing ? t("clusterBackups.keepCa") : undefined}
          onChange={(caCert) => set({ caCert })}
        />
      ) : null}
      <FormButtons gate={gate} onCancel={onCancel} />
    </form>
  )
}

function useScope() {
  const t = useT()
  return (namespaces: string[]) =>
    namespaces.length === 0 || namespaces.includes("*")
      ? t("clusterBackups.wholeCluster")
      : t("common.list", namespaces)
}

/** Why there is no schedule to show. Only `noSchedule` can be set up here. */
function missingSchedule(data: Data) {
  const setup = scheduleSetup(data)
  if (setup === "set") return undefined
  if (setup === "unread") return "scheduleUnread"
  const location = locationSetup(data)
  if (location === "unread") return "locationUnread"
  return location === "none" ? "needLocation" : "noSchedule"
}

function ScheduleSection({ data, gate, onPlan }: { data: Data; gate: Gate; onPlan: OnPlan }) {
  const t = useT()
  const schedule = mainSchedule(data)
  const others = otherSchedules(data)
  const [editing, setEditing] = useState(false)
  const missing = missingSchedule(data)
  return (
    <Section
      id="backup-schedule"
      title={t("clusterBackups.schedule")}
      action={
        schedule && !editing ? (
          <ScheduleActions
            schedule={schedule}
            gate={gate}
            onPlan={onPlan}
            onEdit={() => setEditing(true)}
          />
        ) : null
      }
    >
      {schedule && !editing ? <ScheduleRows data={data} schedule={schedule} /> : null}
      {schedule?.validationErrors.length ? (
        <Alert variant="warn">
          <WarningIcon aria-hidden="true" />
          <AlertDescription>{schedule.validationErrors.join(" ")}</AlertDescription>
        </Alert>
      ) : null}
      {missing && !editing ? (
        <NotShown list={data.schedules} note={t(`clusterBackups.${missing}`)} />
      ) : null}
      {editing || missing === "noSchedule" ? (
        <ScheduleEditor
          initial={scheduleForm(schedule)}
          current={schedule}
          gate={gate}
          onCancel={schedule ? () => setEditing(false) : undefined}
          onReview={(request) => {
            setEditing(false)
            onPlan(request, t("clusterBackups.plan.schedule"))
          }}
        />
      ) : null}
      {others.length > 0 ? <OtherSchedules data={data} schedules={others} /> : null}
    </Section>
  )
}

function ScheduleActions({
  schedule,
  gate,
  onPlan,
  onEdit,
}: {
  schedule: Schemas.VeleroSchedule
  gate: Gate
  onPlan: OnPlan
  onEdit: () => void
}) {
  const t = useT()
  return (
    <div className="flex items-center gap-2">
      <GateTip gate={gate}>
        <Button
          size="xs"
          variant="ghost"
          onClick={() =>
            onPlan(
              { op: "pause", paused: !schedule.paused },
              t(schedule.paused ? "clusterBackups.plan.resume" : "clusterBackups.plan.pause"),
            )
          }
        >
          {t(schedule.paused ? "clusterBackups.resume" : "clusterBackups.pause")}
        </Button>
      </GateTip>
      <GateTip gate={gate}>
        <Button size="xs" variant="outline" onClick={onEdit}>
          {t("clusterBackups.edit")}
        </Button>
      </GateTip>
    </div>
  )
}

function LastSuccess({ schedule }: { schedule: Schemas.VeleroSchedule }) {
  const t = useT()
  if (schedule.lastSuccess) return <Ago iso={schedule.lastSuccess} />
  if (schedule.historyErrors?.length) return t("clusterBackups.historyUnread")
  return t("clusterBackups.noneYet")
}

/** The schedule Zeabur set up, row by row. */
function ScheduleRows({ data, schedule }: { data: Data; schedule: Schemas.VeleroSchedule }) {
  const t = useT()
  const scope = useScope()
  return (
    <Sheet>
      <Facts>
        <Fact label={t("clusterBackups.runs")}>
          <Schedule cron={schedule.cron} />
          {schedule.paused ? (
            <StatusPill health="idle" size="sm" dot={false}>
              {t("backups.paused")}
            </StatusPill>
          ) : null}
        </Fact>
        <Fact label={t("clusterBackups.object")}>
          <span className="min-w-0 truncate type-mono" translate="no">
            <ObjectName link={schedule.object}>{schedule.name}</ObjectName>
          </span>
        </Fact>
        <Fact label={t("clusterBackups.goesTo")}>
          <ScheduleDestination data={data} schedule={schedule} />
        </Fact>
        <Fact label={t("clusterBackups.lastRun")}>
          {schedule.lastBackup ? <Ago iso={schedule.lastBackup} /> : t("clusterBackups.noneYet")}
        </Fact>
        <Fact label={t("clusterBackups.lastGood")}>
          <LastSuccess schedule={schedule} />
        </Fact>
        <Fact label={t("clusterBackups.keeps")}>
          {schedule.keepDays ? t("clusterBackups.keepDays", schedule.keepDays) : "—"}
        </Fact>
        <Fact label={t("clusterBackups.covers")}>
          <span className="min-w-0">{scope(schedule.namespaces)}</span>
        </Fact>
        <Fact label={t("clusterBackups.volumes")}>
          {t(schedule.fsBackup ? "clusterBackups.fsOn" : "clusterBackups.fsOff")}
        </Fact>
      </Facts>
    </Sheet>
  )
}

/** The other schedules, one line each. */
function OtherSchedules({ data, schedules }: { data: Data; schedules: Schemas.VeleroSchedule[] }) {
  const t = useT()
  const scope = useScope()
  return (
    <ul className="flex flex-col">
      {schedules.map((s) => (
        <li
          key={s.name}
          className="flex flex-wrap items-center gap-x-2.5 gap-y-1 border-t border-rule py-2.5 type-meta text-muted-foreground"
        >
          <span className="type-mono text-foreground" translate="no">
            <ObjectName link={s.object}>
              {s.zeabur ? s.name : t("clusterBackups.other", s.name)}
            </ObjectName>
          </span>
          {s.error ? (
            <span className="text-fail-strong" translate="no">
              {reasonOf(s.error)}
            </span>
          ) : (
            <>
              <Schedule cron={s.cron} />
              <span>{scope(s.namespaces)}</span>
              <ScheduleDestination data={data} schedule={s} />
              {s.lastSuccess ? (
                <span>
                  {t("clusterBackups.lastGood")} <Ago iso={s.lastSuccess} />
                </span>
              ) : null}
            </>
          )}
          {s.paused ? (
            <StatusPill health="idle" size="sm" dot={false}>
              {t("backups.paused")}
            </StatusPill>
          ) : null}
        </li>
      ))}
    </ul>
  )
}

function ScheduleEditor({
  initial,
  current,
  gate,
  onCancel,
  onReview,
}: {
  initial: ScheduleForm
  current: Schemas.VeleroSchedule | undefined
  gate: Gate
  onCancel?: () => void
  onReview: (request: Request) => void
}) {
  const t = useT()
  const id = useId()
  const { form, set, setTried, problems, error } = useCheckedForm(initial, scheduleProblems)
  const projects = useQuery(projectsQuery)
  const custom = current && backupTimeOf(current.cron) === undefined ? current.cron : undefined
  const choices = [
    ...new Set([
      ...(projects.data?.items ?? []).filter((p) => p.adopted && !p.system).map((p) => p.name),
      ...form.namespaces,
    ]),
  ].sort()
  const toggle = (name: string, on: boolean) =>
    set({
      namespaces: on ? [...form.namespaces, name] : form.namespaces.filter((n) => n !== name),
    })
  return (
    <form
      className={formBox}
      onSubmit={(event) => {
        event.preventDefault()
        setTried(true)
        if (problems.length === 0) onReview(scheduleRequest(form, current))
      }}
    >
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <ScheduleTime custom={custom} time={form.time} onChange={(time) => set({ time })} />
        <FormField label={t("clusterBackups.keep")} errors={error("keep")}>
          <NumberInput size="sm" value={form.keepDays} onValue={(keepDays) => set({ keepDays })} />
        </FormField>
      </div>
      <fieldset className="flex flex-col gap-2">
        <legend className="mb-2 type-body font-medium text-main">
          {t("clusterBackups.covers")}
        </legend>
        <RadioGroup
          value={form.scope}
          onValueChange={(value) => set({ scope: value as ScheduleForm["scope"] })}
        >
          <RadioOption
            value="cluster"
            label={t("clusterBackups.wholeCluster")}
            description={t("clusterBackups.wholeClusterHint")}
          />
          <RadioOption
            value="projects"
            label={t("clusterBackups.chosenProjects")}
            description={t("clusterBackups.chosenProjectsHint")}
          />
        </RadioGroup>
        {form.scope === "projects" ? (
          <>
            <ul className="max-h-56 divide-y divide-main overflow-y-auto rounded-lg border border-main">
              {choices.map((name) => (
                <li key={name} className="flex h-10 min-w-0 items-center gap-2.5 px-3">
                  <Checkbox
                    id={`${id}-${name}`}
                    checked={form.namespaces.includes(name)}
                    onCheckedChange={(on) => toggle(name, on)}
                  />
                  <Label htmlFor={`${id}-${name}`} className="min-w-0 flex-1">
                    <span className="truncate type-mono" translate="no">
                      {name}
                    </span>
                  </Label>
                </li>
              ))}
            </ul>
            {error("projects").map((message) => (
              <p key={message} className="type-meta text-destructive">
                {message}
              </p>
            ))}
          </>
        ) : null}
      </fieldset>
      <FormButtons gate={gate} onCancel={onCancel} />
    </form>
  )
}

/** The time a schedule runs; a cron of another shape stays until a time is picked. */
function ScheduleTime({
  custom,
  time,
  onChange,
}: {
  custom: string | undefined
  time: BackupTime | undefined
  onChange: (time: BackupTime | undefined) => void
}) {
  const t = useT()
  return (
    <>
      {custom ? (
        <FormField label={t("clusterBackups.time")}>
          <Select
            size="sm"
            className="w-full"
            value={time ? "pick" : "custom"}
            onValueChange={(value) => onChange(value === "pick" ? DEFAULT_TIME : undefined)}
            items={[
              { value: "custom", label: <CustomLabel cron={custom} /> },
              { value: "pick", label: t("clusterBackups.pickTime") },
            ]}
          />
        </FormField>
      ) : null}
      {time ? <BackupTimeField value={time} onChange={onChange} /> : null}
    </>
  )
}

function CustomLabel({ cron }: { cron: string }) {
  const t = useT()
  return <>{t("clusterBackups.asSet", cron)}</>
}

const BACKUPS_SHOWN = 5

function BackupList({ data, gate, onPlan }: { data: Data; gate: Gate; onPlan: OnPlan }) {
  const t = useT()
  const shown = listItems(data.backups) ?? []
  const unread = unreadError(data.backups)
  const total = data.totalBackups ?? 0
  return (
    <Section id="backup-list" title={t("clusterBackups.backups")} count={total || undefined}>
      {unread ? (
        <UnreadList error={unread} />
      ) : shown.length === 0 ? (
        <p className="type-meta text-muted-foreground">{t("clusterBackups.none")}</p>
      ) : (
        <Sheet>
          <FoldedRows items={shown} limit={BACKUPS_SHOWN} keyOf={(b) => b.name}>
            {(b) => <BackupRow backup={b} gate={gate} onPlan={onPlan} />}
          </FoldedRows>
        </Sheet>
      )}
      {total > shown.length ? (
        <p className="type-meta text-muted-foreground">
          {t("clusterBackups.newest", shown.length, total)}
        </p>
      ) : null}
    </Section>
  )
}

const entryLabel = {
  copy: "clusterBackups.copyAction",
  sameName: "clusterBackups.restoreGoneAction",
  choose: "clusterBackups.chooseAction",
} as const

function BackupRow({
  backup,
  gate,
  onPlan,
}: {
  backup: Schemas.VeleroBackup
  gate: Gate
  onPlan: OnPlan
}) {
  const t = useT()
  const [restoring, setRestoring] = useState(false)
  const restorable = backup.outcome === "succeeded" || backup.outcome === "partiallyFailed"
  const facts = useBackupFacts(backup)
  const projects = useQuery(projectsQuery).data?.items ?? []
  return (
    <div className="flex flex-col gap-0.5 px-5 py-3">
      <div className="flex min-w-0 items-center gap-2.5">
        <span className="min-w-0 flex-1 truncate type-mono" translate="no">
          <ObjectName link={backup.object}>{backup.name}</ObjectName>
        </span>
        <StatusPill health={outcomeHealth[backup.outcome]} size="sm">
          {t(`backups.${backup.outcome}`)}
        </StatusPill>
        <Ago
          iso={takenAt(backup)}
          className="shrink-0 text-right type-meta text-muted-foreground sm:w-24"
        />
      </div>
      {backup.error ? (
        <p className="type-meta text-fail-strong" translate="no">
          {reasonOf(backup.error)}
        </p>
      ) : (
        <span className="type-meta text-muted-foreground">{facts.join(t("common.sep"))}</span>
      )}
      <BackupFailure backup={backup} />
      {restorable ? (
        <div className="mt-1 flex flex-wrap items-center gap-2">
          <GateTip gate={gate}>
            <Button
              size="xs"
              variant="outline"
              aria-expanded={restoring}
              onClick={() => setRestoring((v) => !v)}
            >
              {t(entryLabel[restoreEntry(backup.namespaces, projects)])}
            </Button>
          </GateTip>
          <a
            className={buttonVariants({ size: "xs", variant: "ghost" })}
            href={backupDownloadUrl(backup.name)}
            download
          >
            <DownloadSimpleIcon aria-hidden="true" data-icon="inline-start" />
            {t("clusterBackups.download")}
          </a>
        </div>
      ) : null}
      {restoring ? (
        <RestoreForm
          backup={backup}
          gate={gate}
          onCancel={() => setRestoring(false)}
          onPlan={(request, title, action) => {
            setRestoring(false)
            onPlan(request, title, action)
          }}
        />
      ) : null}
    </div>
  )
}

/** A form's values and its problems. A problem shows on its field after the first submit. */
function useCheckedForm<F, P extends LocationProblem | ScheduleProblem>(
  initial: F,
  problemsOf: (form: F) => P[],
) {
  const t = useT()
  const [form, setForm] = useState(initial)
  const [tried, setTried] = useState(false)
  const problems = problemsOf(form)
  const set = (patch: Partial<F>) => setForm((v) => ({ ...v, ...patch }))
  const error = (problem: P) =>
    tried && problems.includes(problem)
      ? [t(`clusterBackups.problem.${problem as LocationProblem | ScheduleProblem}`)]
      : []
  return { form, set, setTried, problems, error }
}

function useBackupFacts(backup: Schemas.VeleroBackup) {
  const t = useT()
  const { locale } = useI18n()
  const scope = useScope()
  const { memory } = useQuantityFormat()
  return [
    scope(backup.namespaces),
    backup.items != null ? t("clusterBackups.items", backup.items, backup.totalItems) : "",
    (backup.bytesErrors?.length ?? 0) > 0
      ? t("clusterBackups.sizeUnknown")
      : backup.bytes
        ? memory(backup.bytes)
        : "",
    backup.errors > 0 ? t("clusterBackups.errors", backup.errors) : "",
    backup.warnings > 0 ? t("clusterBackups.warnings", backup.warnings) : "",
    backup.expiresAt ? t("clusterBackups.keptUntil", formatDate(backup.expiresAt, locale)) : "",
  ].filter(Boolean)
}

function BackupFailure({ backup }: { backup: Schemas.VeleroBackup }) {
  const t = useT()
  if (!backup.failure) return null
  return (
    <p
      className={cn(
        "type-meta",
        backup.outcome === "failed" ? "text-fail-strong" : "text-warn-strong",
      )}
    >
      {t(`clusterBackups.failure.${backup.failure}`)}
      {backup.reason && backup.failure !== "itemsFailed" ? (
        <span className="text-muted-foreground" translate="no">
          {" "}
          {backup.reason}
        </span>
      ) : null}
    </p>
  )
}

/** What a change writes, and applying it; planning writes nothing. */
function PlanDialog({
  request,
  title,
  action,
  onPlan,
  onClose,
}: {
  request: Request
  title: string
  action?: string
  onPlan: OnPlan
  onClose: () => void
}) {
  const t = useT()
  const plan = useQuery(clusterBackupsPlanQuery(request))
  const apply = useMutation({
    mutationFn: (planned: Schemas.BackupsPlan) =>
      applyClusterBackups({ request, writes: planned.writes }),
    onSuccess: () => {
      refresh()
      onClose()
    },
    onError: refresh,
  })
  return (
    <PlanFrame
      title={title}
      plan={plan}
      apply={apply}
      action={action ?? t("plan.apply")}
      ready={(data) => (data?.writes.length ?? 0) > 0}
      onClose={onClose}
    >
      {(data) => (
        <>
          {(data.held?.length ?? 0) > 0 ? null : <Planned writes={data.writes} />}
          {data.copy ? <CopyFacts copy={data.copy} /> : null}
          {request.op === "moveDomains" ? (
            <MoveFacts plan={data} from={request.from} to={request.to} />
          ) : null}
          {request.op === "attachDomains" ? (
            <AttachFacts
              plan={data}
              to={request.to}
              onMove={(from) =>
                onPlan(
                  { op: "moveDomains", from, to: request.to },
                  t("clusterBackups.move.title", request.to),
                  t("clusterBackups.move.action"),
                )
              }
            />
          ) : null}
        </>
      )}
    </PlanFrame>
  )
}

function Planned({ writes }: { writes: Schemas.ClusterWrite[] }) {
  const t = useT()
  return (
    <>
      <ClusterWriteLines
        writes={writes}
        line={(w) => t(`clusterBackups.plan.${writeAction(w)}`, writeThing(t, w))}
      />
      {writes.some((w) => w.target.kind === "Secret") ? (
        <p className="type-meta text-muted-foreground">{t("clusterBackups.plan.keysHidden")}</p>
      ) : null}
      {writes.length > 0 ? <PlanDiffs writes={writes} /> : null}
    </>
  )
}
