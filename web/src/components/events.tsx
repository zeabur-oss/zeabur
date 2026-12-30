// The events of one object, or the few that matter on an overview, newest first, repeats folded
// ("×14").
import { useQuery } from "@tanstack/react-query"
import { eventsAboutQuery } from "@/api/queries"
import { Ago } from "@/components/bits"
import { StatusDot } from "@/components/status"
import { Term } from "@zeabur-oss/design-system/components/term"
import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import { eventWord } from "@/model/events"
import { isWarning, newestFirst, type Event } from "@/model/service"
import { severity } from "@/model/severity"

export function EventList({
  events,
  limit,
  compact,
  plain,
  oneObject,
}: {
  events: Event[]
  limit?: number
  /** Reason and object only, without the note. */
  compact?: boolean
  /** Plain words first for the reasons that have them, the reason beside them, and objects by name. */
  plain?: boolean
  /** Every event is about the same object, so its name is left out. */
  oneObject?: boolean
}) {
  const t = useT()
  const sorted = events.toSorted(newestFirst)
  const shown = limit ? sorted.slice(0, limit) : sorted
  if (shown.length === 0)
    return <p className="py-3 text-sm text-muted-foreground">{t("events.empty")}</p>
  const row = (event: Event) => {
    const warning = isWarning(event)
    const word = plain ? eventWord(event) : undefined
    const regarding = event.regarding
    const object =
      !regarding || oneObject
        ? undefined
        : !plain
          ? `${regarding.kind.toLowerCase()}/${regarding.name}`
          : regarding.kind === "Pod"
            ? t("pod.named", regarding.name)
            : regarding.name
    return (
      <li
        key={event.id}
        className={cn(
          "grid grid-cols-event gap-x-3 border-t border-rule",
          compact ? "py-2" : "py-3",
        )}
      >
        <StatusDot health={warning ? severity.warningEvent : "idle"} className="mt-1.5" />
        <div className="flex min-w-0 flex-col gap-0.5">
          <div className="flex min-w-0 flex-wrap items-center gap-x-2 text-sm">
            <span className="font-semibold">
              <span className="sr-only">
                {warning ? t("events.warning") : t("events.normal")}:{" "}
              </span>
              {word ? (
                <Term detail={event.reason}>{t(`event.word.${word}`, "")}</Term>
              ) : (
                event.reason
              )}
            </span>
            {event.count > 1 ? (
              <span className="type-meta text-muted-foreground">×{event.count}</span>
            ) : null}
            {object ? (
              <span className="min-w-0 truncate type-mono text-muted-foreground" translate="no">
                {object}
              </span>
            ) : null}
          </div>
          {compact ? null : (
            <p className="text-sm break-words text-muted-foreground">{event.note}</p>
          )}
        </div>
        <Ago iso={event.lastSeenAt} className="type-meta text-muted-foreground" />
      </li>
    )
  }

  return (
    <ol className="flex flex-col" aria-label={t("events.label")}>
      {shown.map((event) => row(event))}
    </ol>
  )
}

const noEvents: Event[] = []

/** The events about `objects`, as `asRegarding` names them. */
export function useEventsAbout(project: string, objects: readonly string[]): Event[] {
  return useQuery(eventsAboutQuery(project, objects)).data ?? noEvents
}
