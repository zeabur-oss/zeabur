import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState } from "react"

import { projectQuery } from "@/api/queries/projects"
import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { FormField, TrimmedInput } from "@/components/form-field"
import { saidEdit, useHold, type SaidEdit } from "@/components/plan/draft"
import { useEdit } from "@/components/plan/use-edit"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { usePlanStep } from "@/components/plan/planner"
import { refusedAmong, UnreadKinds } from "@/components/refused"
import { StartFields } from "@/components/start-fields"
import { SettingButton, SettingDrawer, SettingRow, useReadOnly } from "@/components/setting-rows"
import { useT, type Translate } from "@/i18n"
import { describeCron } from "@/lib/cron"
import { serviceLink } from "@/lib/place"
import { fits } from "@/model/rules"
import type { Service } from "@/model/service"
import {
  sameStart,
  startCommand,
  startInvalid,
  startText,
  type StartText,
} from "@/model/start-command"
import { ContainerField } from "@/routes/service/container-field"
import { startSaid, StartWords } from "@/routes/service/start-command"
import { TaskWhen, zoned } from "@/routes/service/task-runs"
import { CardRow } from "@zeabur-oss/design-system/components/card"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Select } from "@zeabur-oss/design-system/components/select"

type Concurrency = Schemas.TaskConcurrency

const NAME = rules["Change.scheduleTask.name"]
const KEPT = rules["Change.scheduleTask.keepSucceeded"]

const keepable = (value: string) => /^\d+$/.test(value) && Number(value) <= KEPT.maximum

/** The tasks made from a service, and the way to add one. */
export function TaskRows({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const [adding, setAdding] = useState(false)
  const data = useQuery(projectQuery(project)).data
  const refused = refusedAmong(data?.errors ?? [], ["cronjobs.batch"])
  if (refused.length)
    return <SettingRow label={t("part.tasks")} hint={<UnreadKinds errors={refused} />} />
  const tasks = (data?.services ?? []).filter(
    (s) => s.kind === "CronJob" && s.schedule?.taskOf === service.name,
  )
  return (
    <>
      <SettingRow
        label={t("part.tasks")}
        hint={tasks.length === 0 ? t("tasks.noneHint") : t("tasks.hint")}
        value={tasks.length === 0 ? t("tasks.none") : undefined}
      >
        <SettingButton onClick={() => setAdding(true)}>{t("tasks.add")}</SettingButton>
      </SettingRow>
      {tasks.map((task) => (
        <CardRow
          key={task.name}
          label={
            <Link
              {...serviceLink(project, task)}
              className="type-mono outline-none hover:underline focus-visible:underline"
              translate="no"
            >
              {task.name}
            </Link>
          }
          description={task.schedule ? <TaskWhen schedule={task.schedule} /> : undefined}
        />
      ))}
      {adding ? (
        <ScheduleTaskDrawer project={project} service={service} onClose={() => setAdding(false)} />
      ) : null}
    </>
  )
}

function taskProblems(
  t: Translate,
  form: {
    name: string
    command?: StartText
    schedule: string
    keepSucceeded: string
    keepFailed: string
  },
) {
  const nameFits = fits(form.name, NAME)
  return {
    name: nameFits ? undefined : t("tasks.badName", NAME.maxLength),
    command:
      form.command && (startInvalid(form.command) || !startCommand(form.command))
        ? t("tasks.needCommand")
        : undefined,
    schedule: form.schedule.trim() ? undefined : t("tasks.needSchedule"),
    keepSucceeded: keepable(form.keepSucceeded) ? undefined : t("tasks.badKeep"),
    keepFailed: keepable(form.keepFailed) ? undefined : t("tasks.badKeep"),
  }
}

function ScheduleTaskDrawer({
  project,
  service,
  onClose,
}: {
  project: string
  service: Service
  onClose: () => void
}) {
  const t = useT()
  const step = usePlanStep(project, onClose)
  const containers = service.containers.filter((c) => !c.init)
  const [container, setContainer] = useState(containers[0]?.name ?? "")
  const [name, setName] = useState(`${service.name}-task`.slice(0, NAME.maxLength))
  const [command, setCommand] = useState(() => startText(undefined))
  const [schedule, setSchedule] = useState("0 3 * * *")
  const [zone, setZone] = useState(() => Intl.DateTimeFormat().resolvedOptions().timeZone)
  const [concurrency, setConcurrency] = useState<Concurrency>("forbid")
  const [keepSucceeded, setKeepSucceeded] = useState("3")
  const [keepFailed, setKeepFailed] = useState("1")
  const [tried, setTried] = useState(false)
  const words = describeCron(t, zoned(schedule.trim(), zone.trim()))
  const problems = taskProblems(t, { name, command, schedule, keepSucceeded, keepFailed })
  const review = (yaml?: boolean) => {
    setTried(true)
    const starts = startCommand(command)
    if (!starts || Object.values(problems).some(Boolean)) return
    step.plan({
      title: t("tasks.planTitle", name, service.name),
      yaml,
      changes: [
        {
          op: "scheduleTask",
          from: { kind: service.kind, name: service.name },
          container: containers.length > 1 ? container : undefined,
          name,
          schedule: schedule.trim(),
          timeZone: zone.trim() || undefined,
          command: starts,
          concurrency,
          keepSucceeded: Number(keepSucceeded),
          keepFailed: Number(keepFailed),
        },
      ],
    })
  }
  const shown = (message?: string) => (tried && message ? [message] : [])
  return (
    <PlanDrawer
      step={step}
      onClose={onClose}
      title={t("tasks.addTitle", service.name)}
      description={t("tasks.addHint", service.name)}
      footer={<ReviewFooter onCancel={onClose} onReview={review} yaml label={t("action.create")} />}
    >
      <ReviewForm onReview={review}>
        <StartFields
          value={command}
          set={(patch) => setCommand((now) => ({ ...now, ...patch }))}
          tried={tried}
          missing={t("tasks.needCommand")}
          example="npm run cleanup"
        />
        <FormField
          label={t("tasks.schedule")}
          hint={words ?? t("tasks.scheduleHint")}
          errors={shown(problems.schedule)}
        >
          <Input
            size="sm"
            mono
            value={schedule}
            autoComplete="off"
            onChange={(event) => setSchedule(event.target.value)}
          />
        </FormField>
        <FormField label={t("tasks.zone")} hint={t("tasks.zoneHint")}>
          <Input
            size="sm"
            mono
            value={zone}
            placeholder="Etc/UTC"
            autoComplete="off"
            onChange={(event) => setZone(event.target.value)}
          />
        </FormField>
        <FormField label={t("tasks.name")} errors={shown(problems.name)}>
          <TrimmedInput size="sm" mono value={name} autoComplete="off" onValue={setName} />
        </FormField>
        <ContainerField containers={containers} value={container} onChange={setContainer} />
        <RunFields
          values={{ concurrency, keepSucceeded, keepFailed }}
          problems={tried ? problems : {}}
          onChange={(key, value) => {
            if (key === "concurrency") setConcurrency(value as Concurrency)
            else if (key === "keepSucceeded") setKeepSucceeded(value)
            else setKeepFailed(value)
          }}
        />
      </ReviewForm>
    </PlanDrawer>
  )
}

/** A CronJob's schedule and how it runs. */
export function ScheduleRow({ service }: { service: Service }) {
  const current = service.schedule
  const containers = service.containers.filter((c) => !c.init)
  return current ? (
    <ScheduleSetting cronJob={service.name} current={current} runsOne={containers.length === 1} />
  ) : null
}

interface ScheduleValues {
  schedule: string
  zone: string
  /** Only for a task with one container. */
  command?: StartText
  concurrency: Concurrency
  keepSucceeded: string
  keepFailed: string
}

const valuesOf = (current: Schemas.TaskSchedule, runsOne: boolean): ScheduleValues => ({
  schedule: current.cron,
  zone: current.timeZone ?? "",
  command: runsOne ? startText(current.command) : undefined,
  concurrency: current.concurrency,
  keepSucceeded: String(current.keepSucceeded),
  keepFailed: String(current.keepFailed),
})

const sameCommand = (before: ScheduleValues, { command }: ScheduleValues) =>
  !before.command || !command || sameStart(before.command, command)

/** The changed command. One that names nothing to run is the image's own. */
const commandEdit = (before: ScheduleValues, values: ScheduleValues) =>
  sameCommand(before, values) || !values.command
    ? {}
    : { command: startCommand(values.command) ?? { type: "program" as const } }

/** The fields the person changed, as one edit; `undefined` when none are. */
function scheduleEdit(
  cronJob: string,
  before: ScheduleValues,
  values: ScheduleValues,
): Extract<Schemas.Change, { op: "editTask" }> | undefined {
  const trimmed = (key: Exclude<keyof ScheduleValues, "command">) => values[key].trim()
  const changed = (key: Exclude<keyof ScheduleValues, "command">) => trimmed(key) !== before[key]
  const edit = {
    op: "editTask" as const,
    cronJob,
    ...(changed("schedule") ? { schedule: trimmed("schedule") } : {}),
    ...(changed("zone") ? { timeZone: trimmed("zone") } : {}),
    ...commandEdit(before, values),
    ...(changed("concurrency") ? { concurrency: values.concurrency } : {}),
    ...(changed("keepSucceeded") ? { keepSucceeded: Number(values.keepSucceeded) } : {}),
    ...(changed("keepFailed") ? { keepFailed: Number(values.keepFailed) } : {}),
  }
  return Object.keys(edit).length > 2 ? edit : undefined
}

function ScheduleSetting({
  cronJob,
  current,
  runsOne,
}: {
  cronJob: string
  current: Schemas.TaskSchedule
  runsOne: boolean
}) {
  const t = useT()
  const readOnly = useReadOnly()
  const { before, value: values, set: setValues, applied } = useEdit(valuesOf(current, runsOne))
  const [open, setOpen] = useState(false)
  const edit = readOnly ? undefined : scheduleEdit(cronJob, before, values)
  useHold(
    "schedule",
    edit
      ? {
          changes: [edit],
          said: scheduleSaid(t, before, values),
          scope: { ops: ["editTask"], workload: { kind: "CronJob", name: cronJob } },
          applied,
        }
      : undefined,
  )
  const problemsOf = (typed: ScheduleValues) => ({
    ...taskProblems(t, { ...typed, name: "task", command: undefined }),
    command: typed.command && startInvalid(typed.command) ? t("start.unclosed") : undefined,
    name: undefined,
  })
  return (
    <SettingRow
      label={t("part.schedule")}
      hint={
        <>
          {scheduleWords(t, values)}
          {values.command ? (
            <span className="block">
              <StartWords command={startCommand(values.command)} />
            </span>
          ) : null}
        </>
      }
    >
      <SettingButton
        label={`${t("common.edit")} ${t("part.schedule")}`}
        onClick={() => setOpen(true)}
      >
        {t("common.edit")}
      </SettingButton>
      {open ? (
        <SettingDrawer
          title={t("part.schedule")}
          description={t("tasks.settingsHint")}
          initial={values}
          invalid={(typed) => Object.values(problemsOf(typed)).some(Boolean)}
          onSave={setValues}
          onClose={() => setOpen(false)}
        >
          {(typed, set, tried) => (
            <ScheduleFields values={typed} problems={problemsOf(typed)} set={set} tried={tried} />
          )}
        </SettingDrawer>
      ) : null}
    </SettingRow>
  )
}

/** The command's edit in words, and the schedule's; other edits read as the schedule's. */
function scheduleSaid(t: Translate, before: ScheduleValues, values: ScheduleValues): SaidEdit[] {
  const [was, now] = [scheduleWords(t, before), scheduleWords(t, values)]
  const command =
    before.command && values.command && !sameCommand(before, values)
      ? saidEdit(t("tasks.command"), startSaid(t, before.command), startSaid(t, values.command))
      : undefined
  const schedule = command && was === now ? undefined : saidEdit(t("part.schedule"), was, now)
  return [command, schedule].filter((words) => words !== undefined)
}

const scheduleWords = (t: Translate, { schedule, zone }: ScheduleValues) =>
  describeCron(t, zoned(schedule.trim(), zone.trim())) ?? [schedule, zone].filter(Boolean).join(" ")

function ScheduleFields({
  values,
  problems,
  set,
  tried,
}: {
  values: ScheduleValues
  problems: { schedule?: string; keepSucceeded?: string; keepFailed?: string }
  set: (patch: Partial<ScheduleValues>) => void
  tried: boolean
}) {
  const t = useT()
  const shown = (message?: string) => (message ? [message] : [])
  const { command } = values
  return (
    <>
      <FormField
        label={t("tasks.schedule")}
        hint={
          describeCron(t, zoned(values.schedule.trim(), values.zone.trim())) ??
          t("tasks.scheduleHint")
        }
        errors={shown(problems.schedule)}
      >
        <Input
          size="sm"
          mono
          value={values.schedule}
          autoComplete="off"
          onChange={(event) => set({ schedule: event.target.value })}
        />
      </FormField>
      <FormField label={t("tasks.zone")} hint={t("tasks.zoneHint")}>
        <Input
          size="sm"
          mono
          value={values.zone}
          placeholder="Etc/UTC"
          autoComplete="off"
          onChange={(event) => set({ zone: event.target.value })}
        />
      </FormField>
      {command ? (
        <StartFields
          value={command}
          set={(patch) => set({ command: { ...command, ...patch } })}
          tried={tried}
          hint={t("start.optional")}
          example="npm run cleanup"
        />
      ) : null}
      <RunFields
        values={values}
        problems={problems}
        onChange={(key, value) => set({ [key]: value })}
      />
    </>
  )
}

/** What happens when a run is still going, and how many runs are kept. */
function RunFields({
  values,
  problems,
  onChange,
}: {
  values: Pick<ScheduleValues, "concurrency" | "keepSucceeded" | "keepFailed">
  problems: { keepSucceeded?: string; keepFailed?: string }
  onChange: (key: "concurrency" | "keepSucceeded" | "keepFailed", value: string) => void
}) {
  const t = useT()
  const shown = (message?: string) => (message ? [message] : [])
  const keep = (key: "keepSucceeded" | "keepFailed") => (
    <FormField label={t(`tasks.${key}`)} errors={shown(problems[key])}>
      <TrimmedInput
        size="sm"
        inputMode="numeric"
        value={values[key]}
        onValue={(value) => onChange(key, value)}
      />
    </FormField>
  )
  return (
    <>
      <FormField label={t("tasks.overlap")}>
        <Select
          size="sm"
          value={values.concurrency}
          onValueChange={(value) => onChange("concurrency", value)}
          items={(["forbid", "allow", "replace"] as const).map((value) => ({
            value,
            label: t(`tasks.overlap.${value}`),
          }))}
        />
      </FormField>
      <div className="grid grid-cols-2 gap-4">
        {keep("keepSucceeded")}
        {keep("keepFailed")}
      </div>
    </>
  )
}
