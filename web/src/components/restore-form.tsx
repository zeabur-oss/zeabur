// The form that restores a database or a volume: when to go back to, where to, and what happens.
import { useState, type ReactNode } from "react"

import { BackupSelect } from "@/components/backup-select"
import { Segmented } from "@/components/bits"
import { FormField, NameField } from "@/components/form-field"
import { PlanDrawer, ReviewForm } from "@/components/plan/plan-drawer"
import { type PlanAsk, usePlanStep } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { useI18n, useT, type Locale, type Translate } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { timeZoneChoice } from "@/lib/stores"
import { inputInstants, inputTime, timeOfInput, utcOffset } from "@/model/database-restore"
import {
  insideRange,
  restoreChoice,
  type Moment,
  type MomentPlace,
  type RestoreChoice,
  type RestoreForm as Form,
  type TimeRange,
} from "@/model/restore-form"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Input } from "@zeabur-oss/design-system/components/input"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

/** The choice between a new disk and the current one. Without it the restore makes a new one. */
interface Places {
  newHint: string
  currentHint: string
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
  /** Where backups go now, said when some are in another place. */
  place?: string
  /** Backups that are shown and can't be chosen. */
  earlier?: MomentPlace[]
  range?: TimeRange
  /** The backup the person chose in the list. */
  start?: string
  places?: Places
  /** The place chosen first; a new one unless it says otherwise. */
  into?: Form["into"]
  newName: {
    label: string
    initial: string
    hint?: string
    problem: (name: string) => string | undefined
  }
  /** What to know before the chosen backup is restored, or the time when none is chosen. */
  note?: (backup?: string, time?: Date) => string | undefined
  /** What the backups are read with, when that isn't how the service is backed up now. */
  source?: (backup?: Moment) => ReactNode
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
  const note =
    form.mode === "backup" ? props.note?.(form.backup) : props.note?.(undefined, form.time)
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
        <WhenField
          form={form}
          set={set}
          moments={moments}
          place={props.place}
          earlier={props.earlier}
          range={range}
        />
        {props.source?.(
          form.mode === "backup" ? moments.find((m) => m.id === form.backup) : undefined,
        )}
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
        {held}
        <Steps lines={lines} missing={props.missing?.(form.into)} />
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

const wholeSecond = (time: Date) => new Date(Math.floor(time.getTime() / 1000) * 1000)

const initialForm = ({ moments, range, start, into, newName }: RestoreFormProps): Form => ({
  mode: range && start === undefined ? "time" : "backup",
  backup: start ?? moments[0]?.id ?? "",
  time: range && wholeSecond(range.to),
  into: into ?? "new",
  name: newName.initial,
  sure: false,
})

/** The chosen time in words. */
function useWhen(form: Form, moments: Moment[]) {
  const { t, locale } = useI18n()
  const at =
    form.mode === "time" ? form.time?.toISOString() : moments.find((m) => m.id === form.backup)?.at
  const utc = timeZoneChoice.useValue() === "utc"
  if (!at) return t("restore.thatTime")
  const shown = formatDayTime(at, locale)
  if (form.mode !== "time" || !form.time || utc) return shown
  return inputInstants(inputTime(form.time, false), false).length > 1
    ? `${shown} (${utcOffset(form.time)})`
    : shown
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
  place,
  earlier = [],
  range,
}: {
  form: Form
  set: (patch: Partial<Form>) => void
  moments: Moment[]
  place?: string
  earlier?: MomentPlace[]
  range?: TimeRange
}) {
  const t = useT()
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
        <BackupSelect
          label={t("restore.when")}
          moments={moments}
          place={place}
          earlier={earlier}
          value={form.backup}
          onValue={(backup) => set({ backup })}
        />
      )}
    </div>
  )
}

/** What the form says about `range`, whose start may not be known. */
function rangeWords(t: Translate, locale: Locale, range: { from?: Date; to: Date }) {
  const day = (at: Date) => formatDayTime(at.toISOString(), locale)
  const to = day(range.to)
  if (!range.from)
    return {
      hint: t("restore.rangeUpTo", to),
      outside: t("restore.outsideUpTo", to),
      use: t("restore.otherRangeUpTo", to),
    }
  const from = day(range.from)
  if (from === to) return { outside: t("restore.outside", from, to), use: t("restore.useTime", to) }
  return {
    hint: t("restore.range", from, to),
    outside: t("restore.outside", from, to),
    use: t("restore.otherRange", from, to),
  }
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
  const [invalid, setInvalid] = useState("")
  const text = time ? inputTime(time, utc) : invalid
  const choices = inputInstants(text, utc)
  const [current, other] =
    time && range.earlier && time <= range.earlier.to
      ? [range.earlier, range]
      : [range, range.earlier]
  const words = rangeWords(t, locale, current)
  const outside = !insideRange(time, range)
  return (
    <>
      <FormField
        label={t("restore.when")}
        hint={outside ? undefined : words.hint}
        errors={outside ? [words.outside] : []}
      >
        <Input
          size="sm"
          type="datetime-local"
          step={1}
          value={text}
          onChange={(event) => {
            const value = event.target.value
            const selected = timeOfInput(value, utc, time)
            setInvalid(selected ? "" : value)
            onTime(selected)
          }}
        />
      </FormField>
      {choices.length > 1 ? (
        <RadioGroup
          aria-label={t("restore.when")}
          value={time?.toISOString()}
          onValueChange={(value) => onTime(new Date(value))}
        >
          {choices.map((at) => (
            <RadioOption
              key={at.toISOString()}
              value={at.toISOString()}
              label={utcOffset(at)}
              disabled={!insideRange(at, range)}
            />
          ))}
        </RadioGroup>
      ) : null}
      {other ? (
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="self-start"
          onClick={() => onTime(wholeSecond(other.to))}
        >
          {rangeWords(t, locale, other).use}
        </Button>
      ) : null}
    </>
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
        <RadioOption value="new" label={t("restore.newDisk")} description={places.newHint} />
        <RadioOption
          value="current"
          label={t("restore.currentDisk")}
          description={places.currentHint}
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
