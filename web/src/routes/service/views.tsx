import { lazy, Suspense, type ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { Segmented } from "@/components/bits"
import { refusedAmong, RefusedKinds } from "@/components/refused"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { useT } from "@/i18n"
import { openShell } from "@/lib/dock"
import { isTask, type Event, type Service } from "@/model/service"
import { refusedPlaces } from "@/routes/project/data"
import type { RequestSearch } from "@/model/request-log"
import { serviceModes, storeModes, type ServiceMode, type ServiceTab } from "@/routes/search"
import { EventsTab } from "@/routes/service/events"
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

type ModeTab = (typeof serviceModes | typeof storeModes)[ServiceMode]

const modeOf: Record<ModeTab, ServiceMode> = {
  deployments: "events",
  logs: "events",
  settings: "yaml",
}

/** A tab's two views: its own, and the one for people who know Kubernetes. */
export function ModeSwitch({
  tab,
  mode,
  onMode,
  children,
}: {
  tab: ModeTab
  mode?: ServiceMode
  onMode: (mode?: ServiceMode) => void
  children?: ReactNode
}) {
  const t = useT()
  const other = modeOf[tab]
  return (
    <div className="flex flex-wrap items-center gap-3">
      <Segmented
        label={t("service.views")}
        value={mode === other ? other : tab}
        onChange={(value) => onMode(value === other ? other : undefined)}
        options={[
          {
            value: tab as ServiceTab | ServiceMode,
            label: t(`tab.${tab}`),
          },
          {
            value: other,
            label: t(`tab.${other}`),
          },
        ]}
      />
      {children}
    </div>
  )
}

/** What the Logs tab lists: what the service wrote, or the requests to it. */
function SourcePicker({
  source,
  onChange,
}: {
  source: "app" | "requests"
  onChange: (source: "app" | "requests") => void
}) {
  const t = useT()
  return (
    <Segmented
      label={t("logs.source")}
      value={source}
      onChange={onChange}
      options={[
        { value: "app", label: t("logs.source.app") },
        { value: "requests", label: t("usage.requests") },
      ]}
    />
  )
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
}: {
  project: string
  service: Service
  pod?: string
  container?: string
  onPodChange: (pod?: string) => void
  previous?: boolean
  onPreviousChange: (previous?: boolean) => void
  /** The filters of the requests, and the request to show the logs around. */
  search: RequestSearch
  onSearch: (change: RequestSearch) => void
}) {
  // Requests reach a service through a Kubernetes Service.
  const reachable = service.endpointNames.length > 0
  const source = reachable && search.source && !search.request ? "requests" : "app"
  const picker = reachable ? (
    <SourcePicker
      source={source}
      onChange={(next) =>
        onSearch({ source: next === "requests" ? next : undefined, request: undefined })
      }
    />
  ) : null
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

export function Events({
  events,
  pod,
  unreadable,
  views,
  onPod,
}: {
  events: Event[]
  pod?: string
  unreadable: Schemas.Status[]
  /** Switches back to the deployments. */
  views?: ReactNode
  onPod: (pod?: string) => void
}) {
  const t = useT()
  return (
    <section aria-label={t("tab.events")} className="flex flex-col gap-3">
      {views ? <SectionHeader id="events" title={t("tab.events")} action={views} /> : null}
      <RefusedKinds errors={refusedAmong(unreadable, refusedPlaces.events)} />
      <EventsTab events={events} pod={pod} onClearPod={() => onPod(undefined)} />
    </section>
  )
}

/** A database's members' logs: no log store history, and its own terminal. */
export function MemberLogs({
  project,
  source,
  pod,
  onPodChange,
  previous,
  onPreviousChange,
}: {
  project: string
  source: LogSource
  pod?: string
  onPodChange: (pod?: string) => void
  previous?: boolean
  onPreviousChange: (previous?: boolean) => void
}) {
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {frame(
        <LogsTab
          project={project}
          source={source}
          pod={pod}
          onPodChange={onPodChange}
          previous={previous}
          onPreviousChange={onPreviousChange}
        />,
      )}
    </div>
  )
}
