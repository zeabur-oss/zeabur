// What went wrong with a service lately, on the Deployments tab.
import { Link } from "@tanstack/react-router"

import { More } from "@/components/bits"
import { FoldedRows, Section } from "@/components/section"
import { useSentence, useT } from "@/i18n"
import { podLogsLink } from "@/lib/place"
import type { Happening, TimelineEntry } from "@/model/changes"
import { statusOf, type Event, type Service } from "@/model/service"
import { activityTone, warningTone } from "@/model/severity"
import { happeningKey, Row } from "@/routes/service/deployment-row"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"

const SHOWN = 5

/** What went wrong lately, newest first, each with the cluster's own words. */
export function Warnings({
  project,
  service,
  warnings,
  incomplete,
  onEvents,
}: {
  project: string
  service: Service
  warnings: Happening[]
  /** The history could not be read, so having none here says nothing. */
  incomplete: boolean
  onEvents: () => void
}) {
  const t = useT()
  if (warnings.length === 0 && incomplete) return null
  return (
    <Section
      id="warnings"
      title={t("deployments.warnings")}
      action={
        warnings.length > 0 ? <More onClick={onEvents}>{t("changes.seeEvents")}</More> : undefined
      }
    >
      {warnings.length === 0 ? (
        <p className="px-5 py-4 type-body text-secondary">{t("deployments.noWarnings")}</p>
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
    </Section>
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
      at={at}
    >
      <Original>{event.note}</Original>
    </Row>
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
      title={write(entry.message)}
      at={entry.at}
      meta={replica ? `${t("events.forPod")} ${replica}` : undefined}
      actions={<LogsLink project={project} service={service} pod={replica} />}
    >
      {note ? <Original>{note}</Original> : null}
    </Row>
  )
}

/** Opens a replica's logs; nothing for a replica that is gone. */
function LogsLink({ project, service, pod }: { project: string; service: Service; pod?: string }) {
  const t = useT()
  if (!pod || !service.pods.some((p) => p.name === pod)) return null
  return (
    <Link
      {...podLogsLink(project, service, pod)}
      className={buttonVariants({ variant: "ghost", size: "xs" })}
      aria-label={t("pod.logsOf", pod)}
    >
      {t("tab.logs")}
    </Link>
  )
}

/** The cluster's own message. */
function Original({ children }: { children: string }) {
  return (
    <span className="type-meta break-words text-tertiary" lang="en" translate="no">
      {children}
    </span>
  )
}
