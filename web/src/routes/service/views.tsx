import {
  frame,
  LogsTab,
  SourcePicker,
  type SourceOption,
  type Source,
} from "@/components/logs/member-logs"
import { lazy } from "react"

import type { Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { ServiceEvents } from "@/components/event-frame"
import { useOpenTerminal } from "@/components/open-terminal"
import { refusedAmong } from "@/components/refused"
import { useT } from "@/i18n"
import { isTask, type Service } from "@/model/service"
import { refusedPlaces } from "@/model/refused-places"
import type { RequestSearch } from "@/model/request-log"

const RequestLog = lazy(() =>
  import("@/routes/service/request-log").then((m) => ({ default: m.RequestLog })),
)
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
  about,
  unreadable,
}: {
  project: string
  service: Service
  /** What the events are about. */
  about: readonly string[]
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
  const open = useOpenTerminal()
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
          about={about}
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
              shell: isTask(service.kind)
                ? undefined
                : (name, container) => open.service(project, service, name, container),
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
