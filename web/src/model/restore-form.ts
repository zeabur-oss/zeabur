// What the restore form of a database or a volume chooses, and when that is enough to start.

/** A finished backup that can be restored. */
export interface Moment {
  id: string
  /** When it was taken; absent when its operator does not say. */
  at?: string
  /** The earlier place it is in; absent for the one backups go to now. */
  place?: string
}

/** Backups in another place than the ones that can be restored. */
export interface MomentPlace {
  place: string
  moments: Moment[]
}

/** The times between which any one can be restored. */
export interface TimeRange {
  /** Absent when nothing says how far back the backups go. */
  from?: Date
  to: Date
  earlier?: { from?: Date; to: Date }
}

export interface RestoreForm {
  mode: "time" | "backup"
  /** The backup, by its `Moment.id`. */
  backup: string
  time?: Date
  into: "new" | "current"
  /** The name of the new database or volume. */
  name: string
  /** The person ticked that the current files are cleared. */
  sure: boolean
}

export interface RestoreChoice {
  /** The time the data is from; absent for a backup that does not say. */
  at?: string
  /** The backup; absent for a time between two. */
  backup?: Moment
  into: { type: "new"; name: string } | { type: "current" }
}

const between = (time: Date, { from, to }: { from?: Date; to: Date }) =>
  (!from || time >= from) && time <= to

export const insideRange = (time: Date | undefined, range: TimeRange | undefined) =>
  !!time && !!range && (between(time, range) || (!!range.earlier && between(time, range.earlier)))

function chosenMoment(form: RestoreForm, moments: Moment[], range: TimeRange | undefined) {
  if (form.mode === "time")
    return form.time && insideRange(form.time, range) ? { at: form.time.toISOString() } : undefined
  const backup = moments.find((m) => m.id === form.backup)
  return backup && { at: backup.at, backup }
}

/** What the form restores, once it says enough. Clearing the current files needs the tick. */
export function restoreChoice(
  form: RestoreForm,
  moments: Moment[],
  range: TimeRange | undefined,
  nameProblem: string | undefined,
): RestoreChoice | undefined {
  const moment = chosenMoment(form, moments, range)
  if (!moment) return undefined
  if (form.into === "current")
    return form.sure ? { ...moment, into: { type: "current" } } : undefined
  return nameProblem === undefined
    ? { ...moment, into: { type: "new", name: form.name } }
    : undefined
}
