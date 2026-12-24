// What went wrong with a service lately, on the Deployments tab.
import { Link } from "@tanstack/react-router"
import CaretRightIcon from "~icons/ph/caret-right"

import { Ago, More } from "@/components/bits"
import { FoldedRows } from "@/components/section"
import { useSentence, useT } from "@/i18n"
import { podLogsLink } from "@/lib/place"
import { isTrouble, type Happening, type TimelineEntry } from "@/model/changes"
import { shortPodName, statusOf, type Event, type Service } from "@/model/service"
import { activityTone, warningTone } from "@/model/severity"
import { writerOf } from "@/routes/project/side"
import { happeningKey, Row } from "@/routes/service/deployment-row"
import { Group } from "@/routes/service/group"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { Timeline, TimelineItem } from "@zeabur-oss/design-system/components/timeline"

const SHOWN = 5

/** What went wrong lately, newest first, each with the cluster's own words, then the other changes. */
export function RecentEvents({
  project,
  service,
  happenings,
  incomplete,
  onEvents,
}: {
  project: string
  service: Service
  happenings: readonly Happening[]
  /** The history could not be read, so having no warnings here says nothing. */
  incomplete: boolean
  onEvents: () => void
}) {
  const t = useT()
  const warnings = happenings.filter(isTrouble)
  return (
    <Group
      id="warnings"
      title={t("deployments.events")}
      action={<More onClick={onEvents}>{t("deployments.allEvents")}</More>}
    >
      {warnings.length === 0 ? (
        <p className="px-4 py-4 text-sm text-secondary">
          {t(incomplete ? "deployments.warningsUnread" : "deployments.noWarnings")}
        </p>
      ) : null}
      <FoldedRows items={warnings} limit={SHOWN} keyOf={happeningKey}>
        {(warning) =>
          warning.kind === "warning" ? (
            <EventRow service={service} event={warning.event} at={warning.at} />
          ) : (
            <TroubleRow project={project} service={service} entry={warning.entry} />
          )
        }
      </FoldedRows>
      <OtherChanges changes={happenings.filter((h) => !isTrouble(h))} />
    </Group>
  )
}

/** The writes of any tool to the service, newest first, as a count that opens. */
function OtherChanges({ changes }: { changes: readonly Happening[] }) {
  const t = useT()
  if (changes.length === 0) return null
  return (
    <div className="px-4 py-3">
      <Collapsible>
        <CollapsibleTrigger variant="disclosure">
          <CaretRightIcon aria-hidden="true" />
          {t("changes.others", changes.length)}
        </CollapsibleTrigger>
        <CollapsibleContent>
          <div className="pt-3">
            <Timeline aria-label={t("changes.activity")}>
              {changes.map((change) =>
                change.kind === "timeline" ? (
                  <ActivityItem key={happeningKey(change)} entry={change.entry} />
                ) : null,
              )}
            </Timeline>
          </div>
        </CollapsibleContent>
      </Collapsible>
    </div>
  )
}

function ActivityItem({ entry }: { entry: TimelineEntry }) {
  const t = useT()
  const write = useSentence()
  const who = writerOf(t, entry.writer)
  return (
    <TimelineItem
      tone={activityTone(entry)}
      time={<Ago iso={entry.at} />}
      title={write(entry.message)}
      meta={who ? t("timeline.by", who) : undefined}
    />
  )
}

/** An event as the cluster has it, while the history could not be read. */
function EventRow({ service, event, at }: { service: Service; event: Event; at?: string }) {
  return (
    <Row
      health={warningTone(event.warning, statusOf(service).health)}
      title={
        <span translate="no">
          {event.reason}
          {event.count > 1 ? ` ×${event.count}` : ""}
        </span>
      }
      facts={[
        at ? <Ago key="at" iso={at} /> : null,
        event.note ? <Original key="note">{event.note}</Original> : null,
      ]}
    />
  )
}

function TroubleRow({
  project,
  service,
  entry,
}: {
  project: string
  service: Service
  entry: TimelineEntry
}) {
  const t = useT()
  const write = useSentence()
  const { replica, note } = entry.message.params ?? {}
  // Trouble of a service that works again is past.
  const { health } = statusOf(service)
  const failing = health !== "ok" && activityTone(entry, health) === "fail"
  return (
    <Row
      health={failing ? "fail" : "warn"}
      title={write(entry.message).replace(/[.。]$/u, "")}
      facts={[
        <Ago key="at" iso={entry.at} />,
        replica ? `${t("events.forPod")} ${shortPodName(service, { name: replica })}` : null,
        note ? <Original key="note">{note}</Original> : null,
      ]}
      actions={<LogsLink project={project} service={service} pod={replica} />}
    />
  )
}

/** Opens a replica's logs; nothing for a replica that is gone. */
function LogsLink({ project, service, pod }: { project: string; service: Service; pod?: string }) {
  const t = useT()
  if (!pod || !service.pods.some((p) => p.name === pod)) return null
  return (
    <Link
      {...podLogsLink(project, service, pod)}
      className={buttonVariants({ variant: "ghost", size: "sm" })}
      aria-label={t("pod.logsOf", pod)}
    >
      {t("deployments.seeLogs")}
    </Link>
  )
}

/** The cluster's own message. */
function Original({ children }: { children: string }) {
  return (
    <span lang="en" translate="no">
      {children}
    </span>
  )
}
