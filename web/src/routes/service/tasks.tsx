import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState } from "react"

import { projectQuery } from "@/api/queries"
import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { FormField, TrimmedInput } from "@/components/form-field"
import { useHold } from "@/components/plan/draft"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { usePlanStep } from "@/components/plan/planner"
import { SettingButton, SettingDrawer, SettingRow, useReadOnly } from "@/components/setting-rows"
import { useT, type Translate } from "@/i18n"
import { describeCron } from "@/lib/cron"
import { serviceLink } from "@/lib/place"
import { fits } from "@/model/rules"
import type { Service } from "@/model/service"
import { ContainerField } from "@/routes/service/container-field"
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
  const tasks = (useQuery(projectQuery(project)).data?.services ?? []).filter(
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
    command: string
    schedule: string
    keepSucceeded: string
    keepFailed: string
  },
) {
  const nameFits = fits(form.name, NAME)
  return {
    name: nameFits ? undefined : t("tasks.badName", NAME.maxLength),
    command: form.command.trim() ? undefined : t("tasks.needCommand"),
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
  const [command, setCommand] = useState("")
  const [schedule, setSchedule] = useState("0 3 * * *")
  const [zone, setZone] = useState(() => Intl.DateTimeFormat().resolvedOptions().timeZone)
  const [concurrency, setConcurrency] = useState<Concurrency>("forbid")
  const [keepSucceeded, setKeepSucceeded] = useState("3")
  const [keepFailed, setKeepFailed] = useState("1")
  const [tried, setTried] = useState(false)
  const words = describeCron(t, zoned(schedule.trim(), zone.trim()))
  const problems = taskProblems(t, { name, command, schedule, keepSucceeded, keepFailed })
  const review = () => {
    setTried(true)
    if (Object.values(problems).some(Boolean)) return
    step.plan({
      title: t("tasks.planTitle", name, service.name),
      changes: [
        {
          op: "scheduleTask",
          from: { kind: service.kind, name: service.name },
          container: containers.length > 1 ? container : undefined,
          name,
          schedule: schedule.trim(),
          timeZone: zone.trim() || undefined,
          command: command.trim(),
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
      footer={<ReviewFooter onCancel={onClose} onReview={review} />}
    >
      <ReviewForm onReview={review}>
        <FormField
          label={t("tasks.command")}
          hint={t("tasks.commandHint")}
          errors={shown(problems.command)}
        >
          <Input
            size="sm"
            mono
            value={command}
            placeholder="npm run cleanup"
            autoComplete="off"
            onChange={(event) => setCommand(event.target.value)}
          />
        </FormField>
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
  return current ? <ScheduleSetting cronJob={service.name} current={current} /> : null
}

interface ScheduleValues {
  schedule: string
  zone: string
  command: string
  concurrency: Concurrency
  keepSucceeded: string
  keepFailed: string
}

const valuesOf = (current: Schemas.TaskSchedule): ScheduleValues => ({
  schedule: current.cron,
  zone: current.timeZone ?? "",
  command: current.command ?? "",
  concurrency: current.concurrency,
  keepSucceeded: String(current.keepSucceeded),
  keepFailed: String(current.keepFailed),
})

/** The fields that differ from the CronJob, as one edit; `undefined` when none do. */
function scheduleEdit(
  cronJob: string,
  current: Schemas.TaskSchedule,
  values: ScheduleValues,
): Extract<Schemas.Change, { op: "editTask" }> | undefined {
  const before = valuesOf(current)
  const trimmed = (key: keyof ScheduleValues) => values[key].trim()
  const changed = (key: keyof ScheduleValues) => trimmed(key) !== before[key]
  const edit = {
    op: "editTask" as const,
    cronJob,
    ...(changed("schedule") ? { schedule: trimmed("schedule") } : {}),
    ...(changed("zone") ? { timeZone: trimmed("zone") } : {}),
    ...(current.command != null && changed("command") ? { command: trimmed("command") } : {}),
    ...(changed("concurrency") ? { concurrency: values.concurrency } : {}),
    ...(changed("keepSucceeded") ? { keepSucceeded: Number(values.keepSucceeded) } : {}),
    ...(changed("keepFailed") ? { keepFailed: Number(values.keepFailed) } : {}),
  }
  return Object.keys(edit).length > 2 ? edit : undefined
}

function ScheduleSetting({ cronJob, current }: { cronJob: string; current: Schemas.TaskSchedule }) {
  const t = useT()
  const readOnly = useReadOnly()
  const [values, setValues] = useState(() => valuesOf(current))
  const [open, setOpen] = useState(false)
  const edit = readOnly ? undefined : scheduleEdit(cronJob, current, values)
  useHold(
    "schedule",
    edit
      ? {
          changes: [edit],
          said: [
            t(
              "draft.fromTo",
              t("part.schedule"),
              scheduleWords(t, valuesOf(current)),
              scheduleWords(t, values),
            ),
          ],
          scope: { ops: ["editTask"], workload: { kind: "CronJob", name: cronJob } },
        }
      : undefined,
  )
  const problemsOf = (typed: ScheduleValues) => ({
    ...taskProblems(t, {
      ...typed,
      name: "task",
      command: current.command == null ? "-" : typed.command,
    }),
    name: undefined,
  })
  return (
    <SettingRow
      label={t("part.schedule")}
      hint={
        <>
          {scheduleWords(t, values)}
          {values.command ? (
            <span className="block type-mono wrap-anywhere" translate="no">
              {values.command}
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
          {(typed, set) => (
            <ScheduleFields
              values={typed}
              shell={current.command != null}
              problems={problemsOf(typed)}
              set={set}
            />
          )}
        </SettingDrawer>
      ) : null}
    </SettingRow>
  )
}

const scheduleWords = (t: Translate, { schedule, zone }: ScheduleValues) =>
  describeCron(t, zoned(schedule.trim(), zone.trim())) ?? [schedule, zone].filter(Boolean).join(" ")

function ScheduleFields({
  values,
  shell,
  problems,
  set,
}: {
  values: ScheduleValues
  /** Whether the task runs a command of its own, which can be changed. */
  shell: boolean
  problems: { schedule?: string; command?: string; keepSucceeded?: string; keepFailed?: string }
  set: (patch: Partial<ScheduleValues>) => void
}) {
  const t = useT()
  const shown = (message?: string) => (message ? [message] : [])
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
      {shell ? (
        <FormField
          label={t("tasks.command")}
          hint={t("tasks.commandHint")}
          errors={shown(problems.command)}
        >
          <Input
            size="sm"
            mono
            value={values.command}
            autoComplete="off"
            onChange={(event) => set({ command: event.target.value })}
          />
        </FormField>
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
