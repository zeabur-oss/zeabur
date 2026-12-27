// A Velero schedule: what it does, and the form that sets it.
import { Fact, Facts } from "@zeabur-oss/design-system/components/facts"
import { CardRow, Card } from "@zeabur-oss/design-system/components/card"
import { useQuery } from "@tanstack/react-query"
import { useId } from "react"

import { isUnread, type Schemas } from "@/api/client"
import { projectsQuery } from "@/api/queries"
import { ObjectName } from "@/components/backups"
import { Ago } from "@/components/bits"
import { FormField, NumberInput } from "@/components/form-field"
import type { Gate } from "@/components/gate"
import { BackupTimeField } from "@/components/s3-fields"
import { Schedule } from "@/components/schedule"
import { StatusPill } from "@/components/status"
import { Problem } from "@/components/problem"
import { useI18n, useT } from "@/i18n"
import { type BackupTime, backupTimeOf, newTime } from "@/lib/backup-time"
import { formatGoDuration } from "@/lib/format"
import {
  scheduleLocation,
  scheduleProblems,
  scheduleRequest,
  type ScheduleForm,
} from "@/model/cluster-backups"
import { formBox, useCheckedForm } from "@/routes/cluster/backup-form"
import { LocationState, LocationProblem } from "@/routes/cluster/backup-location"
import { FormButtons } from "@/routes/cluster/form-parts"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Label } from "@zeabur-oss/design-system/components/label"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"
import { Select } from "@zeabur-oss/design-system/components/select"

type Data = Schemas.ClusterBackups
type Request = Schemas.BackupsPlanRequest

export function useScope() {
  const t = useT()
  return (namespaces: string[]) =>
    namespaces.length === 0 || namespaces.includes("*")
      ? t("clusterBackups.wholeCluster")
      : t("common.list", namespaces)
}

function LastSuccess({ schedule }: { schedule: Schemas.VeleroSchedule }) {
  const t = useT()
  if (schedule.lastSuccess) return <Ago iso={schedule.lastSuccess} />
  if (schedule.historyErrors?.length) return t("clusterBackups.historyUnread")
  return t("clusterBackups.noneYet")
}

/** The schedule Zeabur set up, row by row. */
export function ScheduleRows({ data, schedule }: { data: Data; schedule: Schemas.VeleroSchedule }) {
  const { t, locale } = useI18n()
  const scope = useScope()
  return (
    <Card>
      <Facts>
        <Fact label={t("clusterBackups.runs")}>
          <Schedule cron={schedule.cron} />
          {schedule.paused ? (
            <StatusPill health="idle" dot={false}>
              {t("backups.paused")}
            </StatusPill>
          ) : null}
        </Fact>
        <Fact label={t("clusterBackups.table.name")}>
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
          {schedule.keepDays
            ? t("clusterBackups.keepDays", schedule.keepDays)
            : schedule.ttl
              ? formatGoDuration(schedule.ttl, locale)
              : "—"}
        </Fact>
        <Fact label={t("clusterBackups.covers")}>
          <span className="min-w-0">{scope(schedule.namespaces)}</span>
        </Fact>
        <Fact label={t("clusterBackups.volumes")}>
          {t(schedule.fsBackup ? "clusterBackups.fsOn" : "clusterBackups.fsOff")}
        </Fact>
      </Facts>
    </Card>
  )
}

export function ScheduleEditor({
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
  const { t, locale } = useI18n()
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
        <FormField
          label={t("clusterBackups.keep")}
          hint={current && current.keepDays == null ? t("clusterBackups.keepCustom") : undefined}
          errors={error("keep")}
        >
          <NumberInput
            placeholder={current?.ttl ? formatGoDuration(current.ttl, locale) : undefined}
            value={form.keepDays}
            onValue={(days, text) =>
              set({ keepDays: initial.keepDays === undefined && !text.trim() ? undefined : days })
            }
          />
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
            {isUnread(projects) ? <Problem error={projects.error} /> : null}
            <Card>
              <ul className="max-h-56 overflow-y-auto">
                {choices.map((name) => (
                  <CardRow
                    key={name}
                    as="li"
                    className="flex-row items-center"
                    label={
                      <Label htmlFor={`${id}-${name}`} className="min-w-0 flex-1">
                        <span className="truncate type-mono" translate="no">
                          {name}
                        </span>
                      </Label>
                    }
                  >
                    <Checkbox
                      id={`${id}-${name}`}
                      checked={form.namespaces.includes(name)}
                      onCheckedChange={(on) => toggle(name, on)}
                    />
                  </CardRow>
                ))}
              </ul>
            </Card>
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
            className="w-full"
            value={time ? "pick" : "custom"}
            onValueChange={(value) => onChange(value === "pick" ? newTime() : undefined)}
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

/** The location a schedule's backups go to, and whether Velero can reach it now. */
export function ScheduleDestination({
  data,
  schedule,
}: {
  data: Data
  schedule: Schemas.VeleroSchedule
}) {
  const t = useT()
  const location = scheduleLocation(data, schedule)
  if (!location && schedule.locationErrors?.length)
    return <span className="type-meta text-secondary">{t("clusterBackups.locationUnread")}</span>
  if (!schedule.location)
    return <span className="type-meta text-fail-strong">{t("clusterBackups.noDefault")}</span>
  return (
    <>
      <span className="type-mono text-main" translate="no">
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
