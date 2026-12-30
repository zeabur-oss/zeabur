// The logs of replicas and their events, as every page with a Logs tab shows them.
import { lazy, Suspense, type ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { Segmented } from "@/components/bits"
import { ServiceEvents } from "@/components/event-frame"
import type { LogSource } from "@/components/logs/toolbar"
import { refusedAmong } from "@/components/refused"
import { useT } from "@/i18n"
import { refusedPlaces } from "@/model/refused-places"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

export const LogsTab = lazy(() =>
  import("@/components/logs/tab").then((m) => ({ default: m.LogsTab })),
)

export const frame = (child: ReactNode) => (
  <Suspense fallback={<Skeleton variant="card" className="min-h-96 w-full flex-1" />}>
    {child}
  </Suspense>
)

export type Source = "app" | "requests" | "events"

export type SourceOption = { value: Source; label: string }

/** What the Logs tab lists: what was written, the requests to a service, or what Kubernetes did.
 * Nothing to choose for a person who may read the events alone. */
export function SourcePicker({
  sources,
  source,
  onChange,
}: {
  sources: SourceOption[]
  source: Source
  onChange: (source: Source) => void
}) {
  const t = useT()
  return <Segmented label={t("logs.source")} value={source} onChange={onChange} options={sources} />
}

/** The logs of a database's or an object store's replicas, without the log store's history, and
 * its events. */
export function MemberLogs({
  project,
  source,
  about,
  unreadable,
  showsEvents,
  onSource,
  pod,
  onPodChange,
  previous,
  onPreviousChange,
}: {
  project: string
  source: LogSource
  /** What the events are about. */
  about: readonly string[]
  unreadable: Schemas.Status[]
  showsEvents: boolean
  onSource: (source?: "events") => void
  pod?: string
  onPodChange: (pod?: string) => void
  previous?: boolean
  onPreviousChange: (previous?: boolean) => void
}) {
  const t = useT()
  const logs = useLogsReadable(project)
  const picker = logs ? (
    <SourcePicker
      sources={[
        { value: "app", label: t("tab.logs") },
        { value: "events", label: t("tab.events") },
      ]}
      source={showsEvents ? "events" : "app"}
      onChange={(next) => onSource(next === "events" ? next : undefined)}
    />
  ) : null
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {showsEvents || !logs ? (
        <ServiceEvents
          project={project}
          about={about}
          pod={pod}
          onAllPods={() => onPodChange(undefined)}
          refused={refusedAmong(unreadable, refusedPlaces.events)}
          picker={picker}
        />
      ) : (
        frame(
          <LogsTab
            project={project}
            source={source}
            pod={pod}
            onPodChange={onPodChange}
            previous={previous}
            onPreviousChange={onPreviousChange}
            picker={picker}
          />,
        )
      )}
    </div>
  )
}
