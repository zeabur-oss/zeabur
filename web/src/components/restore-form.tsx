// The form that restores a database or a volume: when to go back to, where to, and what happens.
import { useState, type ReactNode } from "react"

import { Segmented } from "@/components/bits"
import { FormField, NameField } from "@/components/form-field"
import { PlanDrawer, ReviewForm } from "@/components/plan/plan-drawer"
import { type PlanAsk, usePlanStep } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { useI18n, useT } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { timeZoneChoice } from "@/lib/stores"
import { inputTime, timeOfInput } from "@/model/database-restore"
import {
  insideRange,
  restoreChoice,
  type Moment,
  type RestoreChoice,
  type RestoreForm as Form,
  type TimeRange,
} from "@/model/restore-form"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Input } from "@zeabur-oss/design-system/components/input"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"
import { Select } from "@zeabur-oss/design-system/components/select"

/** What restoring over the current files offers; a database is always restored into a new one. */
interface Places {
  /** Why a new one cannot be used, when it cannot. */
  noNew?: string
  /** Why the current one cannot be restored over, when it cannot. */
  noCurrent?: string
  /** What the person ticks before the current files are cleared. */
  understood: string
  /** What the current one waits for first; the restore cannot start while it is there. */
  held?: ReactNode
}

interface RestoreFormProps {
  project: string
  /** The database or the service whose volume it is. */
  name: string
  moments: Moment[]
  range?: TimeRange
  /** Why the range starts later than the oldest backup, or is missing. */
  rangeNote?: string
  /** The backup the person chose in the list. */
  start?: string
  places?: Places
  newName: {
    label: string
    initial: string
    hint?: string
    problem: (name: string) => string | undefined
  }
  /** What to know before the chosen backup is restored, or a time when none is chosen. */
  note?: (backup?: string) => string | undefined
  /** What happens, in order, for the time in words. */
  steps: (when: string, into: Form["into"], name: string) => string[]
  /** What the restored data will not have. */
  missing?: (into: Form["into"]) => string
  /** The changes that do it. */
  plan: (choice: RestoreChoice, when: string) => Promise<Omit<PlanAsk, "summary">>
  onClose: () => void
}

export function RestoreForm(props: RestoreFormProps) {
  const t = useT()
  const { project, name, moments, range, places, newName, onClose } = props
  const [form, setForm] = useState<Form>(() => initialForm(props))
  const set = (patch: Partial<Form>) => setForm((f) => ({ ...f, ...patch }))
  const problem = newName.problem(form.name)
  const held = form.into === "current" && places?.held
  const choice = held ? undefined : restoreChoice(form, moments, range, problem)
  const when = useWhen(form, moments)
  const note = props.note?.(form.mode === "backup" ? form.backup : undefined)
  const lines = props.steps(when, form.into, form.name)
  const { step, failure, busy, start } = useStart(project, onClose, () =>
    choice
      ? props.plan(choice, when).then((ask) => ({
          ...ask,
          summary: {
            lines,
            action: t(form.into === "current" ? "restore.clearAndStart" : "restore.start"),
          },
        }))
      : undefined,
  )
  return (
    <PlanDrawer
      step={step}
      onClose={onClose}
      title={t("restore.title", name)}
      footer={
        <StartFooter
          into={form.into}
          disabled={busy || !choice}
          onCancel={onClose}
          onStart={start}
        />
      }
    >
      <ReviewForm onReview={start}>
        <WhenField form={form} set={set} moments={moments} range={range} />
        {props.rangeNote && (form.mode === "time" || !range) ? (
          <p className="type-meta text-secondary">{props.rangeNote}</p>
        ) : null}
        {note ? <p className="type-body text-secondary">{note}</p> : null}
        {places ? <WhereField places={places} into={form.into} set={set} /> : null}
        {form.into === "new" ? (
          <NameField
            label={newName.label}
            hint={newName.hint}
            error={problem}
            value={form.name}
            onChange={(value) => set({ name: value })}
          />
        ) : null}
        <Steps lines={lines} missing={props.missing?.(form.into)} />
        {held}
        {places && form.into === "current" && !held ? (
          <label className="flex items-start gap-2.5 type-body text-main">
            <Checkbox checked={form.sure} onCheckedChange={(on) => set({ sure: on === true })} />
            {places.understood}
          </label>
        ) : null}
        {failure ? <Problem error={failure} /> : null}
      </ReviewForm>
    </PlanDrawer>
  )
}

const initialForm = ({ moments, range, start, places, newName }: RestoreFormProps): Form => ({
  mode: range && start === undefined ? "time" : "backup",
  backup: start ?? moments[0]?.id ?? "",
  time: range?.to,
  into: places?.noNew ? "current" : "new",
  name: newName.initial,
  sure: false,
})

/** The chosen time in words. */
function useWhen(form: Form, moments: Moment[]) {
  const { t, locale } = useI18n()
  const at =
    form.mode === "time" ? form.time?.toISOString() : moments.find((m) => m.id === form.backup)?.at
  return at ? formatDayTime(at, locale) : t("restore.thatTime")
}

/** Plans the restore, then hands over to the drawer's plan step. */
function useStart(project: string, onClose: () => void, ask: () => Promise<PlanAsk> | undefined) {
  const step = usePlanStep(project, onClose)
  const [failure, setFailure] = useState<unknown>(undefined)
  const [busy, setBusy] = useState(false)
  const start = () => {
    const asked = busy ? undefined : ask()
    if (!asked) return
    setFailure(undefined)
    setBusy(true)
    asked
      .then(step.plan)
      .catch(setFailure)
      .finally(() => setBusy(false))
  }
  return { step, failure, busy, start }
}

function StartFooter({
  into,
  disabled,
  onCancel,
  onStart,
}: {
  into: Form["into"]
  disabled: boolean
  onCancel: () => void
  onStart: () => void
}) {
  const t = useT()
  const clears = into === "current"
  return (
    <div className="flex items-center justify-end gap-2">
      <Button variant="ghost" size="sm" onClick={onCancel}>
        {t("edit.cancel")}
      </Button>
      <Button
        size="sm"
        variant={clears ? "destructive" : "default"}
        disabled={disabled}
        onClick={onStart}
      >
        {t(clears ? "restore.clearAndStart" : "restore.start")}
      </Button>
    </div>
  )
}

function WhenField({
  form,
  set,
  moments,
  range,
}: {
  form: Form
  set: (patch: Partial<Form>) => void
  moments: Moment[]
  range?: TimeRange
}) {
  const { t, locale } = useI18n()
  return (
    <div className="flex flex-col gap-3">
      {range && moments.length > 0 ? (
        <Segmented
          label={t("restore.when")}
          value={form.mode}
          onChange={(mode) => set({ mode })}
          options={[
            { value: "time", label: t("restore.byTime") },
            { value: "backup", label: t("restore.byBackup") },
          ]}
        />
      ) : null}
      {form.mode === "time" && range ? (
        <TimeField time={form.time} range={range} onTime={(time) => set({ time })} />
      ) : (
        <FormField label={t("restore.when")}>
          <Select
            size="sm"
            className="w-full"
            value={form.backup}
            onValueChange={(backup) => set({ backup })}
            items={moments.map((m) => ({
              value: m.id,
              label: m.at ? formatDayTime(m.at, locale) : m.id,
            }))}
          />
        </FormField>
      )}
    </div>
  )
}

/** A time in the zone the page shows times in, to the second. */
function TimeField({
  time,
  range,
  onTime,
}: {
  time: Date | undefined
  range: TimeRange
  onTime: (time: Date | undefined) => void
}) {
  const { t, locale } = useI18n()
  const utc = timeZoneChoice.useValue() === "utc"
  const [text, setText] = useState(() => (time ? inputTime(time, utc) : ""))
  const from = formatDayTime(range.from.toISOString(), locale)
  const to = formatDayTime(range.to.toISOString(), locale)
  const outside = !insideRange(time, range)
  return (
    <FormField
      label={t("restore.when")}
      hint={outside ? undefined : t("restore.range", from, to)}
      errors={outside ? [t("restore.outside", from, to)] : []}
    >
      <Input
        size="sm"
        type="datetime-local"
        step={1}
        min={inputTime(range.from, utc)}
        max={inputTime(range.to, utc)}
        value={text}
        onChange={(event) => {
          setText(event.target.value)
          onTime(timeOfInput(event.target.value, utc))
        }}
      />
    </FormField>
  )
}

function WhereField({
  places,
  into,
  set,
}: {
  places: Places
  into: Form["into"]
  set: (patch: Partial<Form>) => void
}) {
  const t = useT()
  return (
    <div className="flex flex-col gap-2">
      <span id="restore-where" className="type-body font-medium text-main">
        {t("restore.where")}
      </span>
      <RadioGroup
        aria-labelledby="restore-where"
        value={into}
        onValueChange={(value) => set({ into: value as Form["into"], sure: false })}
      >
        <RadioOption
          value="new"
          disabled={!!places.noNew}
          label={t("restore.newDisk")}
          description={places.noNew ?? t("restore.newDiskHint")}
        />
        <RadioOption
          value="current"
          disabled={!!places.noCurrent}
          label={t("restore.currentDisk")}
          description={places.noCurrent ?? t("restore.currentDiskHint")}
        />
      </RadioGroup>
    </div>
  )
}

export function Steps({ lines, missing }: { lines: string[]; missing?: ReactNode }) {
  const t = useT()
  return (
    <section aria-label={t("restore.happens")} className="flex flex-col gap-2">
      <span className="type-body font-medium text-main">{t("restore.happens")}</span>
      <ol className="flex list-decimal flex-col gap-2 pl-5 type-body text-main marker:text-tertiary">
        {lines.map((line) => (
          <li key={line}>{line}</li>
        ))}
      </ol>
      {missing ? <p className="type-meta text-secondary">{missing}</p> : null}
    </section>
  )
}
