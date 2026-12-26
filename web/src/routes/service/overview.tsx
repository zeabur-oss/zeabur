import type { Schemas } from "@/api/client"
import type { Edge } from "@/model/connections"
import { isTask, sitesOf, type Network, type Service } from "@/model/service"
import type { ServicePlace } from "@/routes/search"
import { ScheduleActivity, ServiceActivity } from "@/routes/service/activity"
import { ServiceDetails } from "@/routes/service/details"
import { LogTail, useFailedRun } from "@/routes/service/log-tail"
import { useNotices } from "@/routes/service/notices"
import { ServiceSecurity } from "@/routes/service/overview-security"
import { ServiceNumbers, useFacts } from "@/routes/service/service-numbers"
import { useStanding } from "@/routes/service/standing"

type OnTab = (place: ServicePlace, pod?: string) => void

/** Whether the service is used and works, what it is, and what happened to it lately. */
export function OverviewTab({
  project,
  service,
  services,
  network,
  unreadable,
  edges,
  onTab,
  onDomain,
}: {
  project: string
  service: Service
  services: Service[]
  network: Network
  unreadable: Schemas.Status[]
  edges: Edge[]
  onTab: OnTab
  /** Opens a domain on Networking. */
  onDomain: (address: string) => void
}) {
  const facts = useFacts(project, service, network)
  const standing = useStanding(project, service)
  const visited = sitesOf(network, service).length > 0
  const notices = useNotices({ project, service, standing, visited, onTab, onDomain })
  const failed = useFailedRun(project, service)
  const shown = { project, service, onTab }
  const className = failed ? "@3xl:col-span-2" : undefined
  return (
    <div className="@container">
      <div className="flex flex-col gap-4 @3xl:gap-5">
        <ServiceNumbers project={project} service={service} facts={facts}>
          {notices}
        </ServiceNumbers>
        <ServiceSecurity
          {...shown}
          network={network}
          loaded={facts.slots !== undefined && !facts.slots.includes(undefined)}
        />
        <div className="grid gap-4 @3xl:grid-cols-2 @3xl:gap-5">
          <ServiceDetails
            {...shown}
            services={services}
            network={network}
            unreadable={unreadable}
            edges={edges}
            facts={facts}
          />
          {failed ? <LogTail project={project} service={service} run={failed} /> : null}
          {service.schedule ? (
            <ScheduleActivity {...shown} className={className} />
          ) : isTask(service.kind) ? null : (
            <ServiceActivity {...shown} className={className} />
          )}
        </div>
      </div>
    </div>
  )
}
