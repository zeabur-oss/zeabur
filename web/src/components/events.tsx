import { EmptyLine } from "@zeabur-oss/design-system/components/empty"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
// The events of one object, or the few that matter on an overview, newest first, repeats folded
// ("×14").
import { Ago } from "@/components/bits"
import { StatusDot } from "@/components/status"
import { Term } from "@zeabur-oss/design-system/components/term"
import { useT } from "@/i18n"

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
  if (shown.length === 0) return <EmptyLine>{t("events.empty")}</EmptyLine>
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
      <ListRow
        key={event.id}
        leading={<StatusDot health={warning ? severity.warningEvent : "idle"} />}
        title={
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
              <span className="type-meta text-secondary">×{event.count}</span>
            ) : null}
            {object ? (
              <span className="min-w-0 truncate type-mono text-secondary" translate="no">
                {object}
              </span>
            ) : null}
          </div>
        }
        description={compact ? undefined : event.note}
        meta={<Ago iso={event.lastSeenAt} />}
      />
    )
  }

  return (
    <ol className="flex flex-col" aria-label={t("events.label")}>
      {shown.map((event) => row(event))}
    </ol>
  )
}
