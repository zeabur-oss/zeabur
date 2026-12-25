import { lazy, Suspense, type ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { Segmented } from "@/components/bits"
import { ServiceEvents } from "@/components/event-frame"
import { refusedAmong } from "@/components/refused"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { useT } from "@/i18n"
import { openShell } from "@/lib/dock"
import { isTask, type Event, type Service } from "@/model/service"
import { refusedPlaces } from "@/routes/project/data"
import type { RequestSearch } from "@/model/request-log"
import type { ServiceMode } from "@/routes/search"
import type { LogSource } from "@/routes/service/log-toolbar"

const RequestLog = lazy(() =>
  import("@/routes/service/request-log").then((m) => ({ default: m.RequestLog })),
)
const LogsTab = lazy(() => import("@/routes/service/logs").then((m) => ({ default: m.LogsTab })))

const frame = (child: ReactNode) => (
  <Suspense fallback={<Skeleton variant="card" className="min-h-96 w-full flex-1" />}>
    {child}
  </Suspense>
)

/** Settings as fields, or as YAML for people who know Kubernetes. */
export function ModeSwitch({
  mode,
  onMode,
  children,
}: {
  mode?: ServiceMode
  onMode: (mode?: ServiceMode) => void
  children?: ReactNode
}) {
  const t = useT()
  return (
    <div className="flex flex-wrap items-center gap-3">
      <Segmented<"settings" | "yaml">
        label={t("service.views")}
        value={mode ?? "settings"}
        onChange={(value) => onMode(value === "yaml" ? value : undefined)}
        options={[
          { value: "settings", label: t("tab.settings") },
          { value: "yaml", label: t("tab.yaml") },
        ]}
      />
      {children}
    </div>
  )
}

type Source = "app" | "requests" | "events"

type SourceOption = { value: Source; label: string }

/** What the Logs tab lists: what was written, the requests to a service, or what Kubernetes did.
 * Nothing to choose for a person who may read the events alone. */
function SourcePicker({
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

function ServiceSourcePicker({
  reachable,
  source,
  onSearch,
}: {
  reachable: boolean
  source: Source
  onSearch: (change: RequestSearch) => void
}) {
  const t = useT()
  const requests: SourceOption[] = reachable
    ? [{ value: "requests", label: t("usage.requests") }]
    : []
  return (
    <SourcePicker
      sources={[
        { value: "app", label: t("logs.source.app") },
        ...requests,
        { value: "events", label: t("tab.events") },
      ]}
      source={source}
      onChange={(next) =>
        onSearch({ source: next === "app" ? undefined : next, request: undefined })
      }
    />
  )
}

/** The list the address asks for, or the logs when the service has no such list. */
function askedSource({ request, source }: RequestSearch, reachable: boolean): Source {
  if (!source || request || (source === "requests" && !reachable)) return "app"
  return source
}

export function Logs({
  project,
  service,
  pod,
  onPodChange,
  container,
  previous,
  onPreviousChange,
  search,
  onSearch,
  events,
  unreadable,
}: {
  project: string
  service: Service
  events: Event[]
  unreadable: Schemas.Status[]
  pod?: string
  container?: string
  onPodChange: (pod?: string) => void
  previous?: boolean
  onPreviousChange: (previous?: boolean) => void
  /** The filters of the requests, and the request to show the logs around. */
  search: RequestSearch
  onSearch: (change: RequestSearch) => void
}) {
  const logs = useLogsReadable(project)
  // Requests reach a service through a Kubernetes Service.
  const reachable = service.endpointNames.length > 0
  const source = logs ? askedSource(search, reachable) : "events"
  const picker = logs ? (
    <ServiceSourcePicker reachable={reachable} source={source} onSearch={onSearch} />
  ) : null
  if (source === "events")
    return (
      <div className="flex min-h-0 flex-1 flex-col">
        <ServiceEvents
          project={project}
          events={events}
          pod={pod}
          onAllPods={() => onPodChange(undefined)}
          refused={refusedAmong(unreadable, refusedPlaces.events)}
          picker={picker}
        />
      </div>
    )
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {frame(
        source === "requests" ? (
          <RequestLog
            project={project}
            service={service}
            picker={picker}
            search={search}
            onSearch={onSearch}
          />
        ) : (
          <LogsTab
            project={project}
            source={{
              name: service.name,
              pods: service.pods,
              containers: service.containers.map((c) => c.name),
              history: service,
              shell: isTask(service.kind) ? undefined : (name) => openShell(project, service, name),
            }}
            pod={pod}
            onPodChange={onPodChange}
            container={container}
            previous={previous}
            onPreviousChange={onPreviousChange}
            picker={picker}
            request={search.request}
          />
        ),
      )}
    </div>
  )
}

/** The logs of a database's or an object store's replicas, without the log store's history, and
 * its events. */
export function MemberLogs({
  project,
  source,
  events,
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
  events: Event[]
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
          events={events}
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
