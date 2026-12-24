// The changes of a project's services by day, from its timeline.
import type { Schemas } from "@/api/client"

type Entry = Schemas.TimelineEntry

/** Whether someone or a tool changed the service. Warnings and crashes are no changes, and the
 * cluster's own controllers only carry out what others asked for. */
export const isChange = (entry: Entry) =>
  (entry.kind === "release" || entry.kind === "write") && entry.writer?.tool !== "controller"

export const workloadKey = ({ kind, name }: { kind: string; name: string }) => `${kind}/${name}`

const DAY = 86_400_000

/** The entries of each day in `timeZone`, in the order they came. `ago` is 0 for today and 1 for
 * yesterday. */
export function daysOf(entries: readonly Entry[], now: number, timeZone?: string) {
  // The Swedish form is ISO 8601, so two days compare as dates whatever the zone.
  const format = new Intl.DateTimeFormat("sv-SE", { dateStyle: "short", timeZone })
  const today = Date.parse(format.format(now))
  const days = new Map<string, Entry[]>()
  for (const entry of entries) {
    const day = format.format(new Date(entry.at))
    days.set(day, [...(days.get(day) ?? []), entry])
  }
  return [...days].map(([day, items]) => ({
    day,
    ago: Math.round((today - Date.parse(day)) / DAY),
    items,
  }))
}

/** The versions of an image change, or the images themselves when more than the version differs. */
export function versionsOf({ before, after }: Schemas.ImageChange): [string, string] {
  const split = (image: string) => {
    const at = image.lastIndexOf(":")
    return at > image.lastIndexOf("/") ? [image.slice(0, at), image.slice(at + 1)] : [image, ""]
  }
  const [from, old] = split(before)
  const [to, next] = split(after)
  const versions = from === to && old && next && !before.includes("@") && !after.includes("@")
  return versions ? [old, next] : [before, after]
}
