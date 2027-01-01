// The services Falco saw do something serious in the last 7 days, one row each in Needs attention.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { createContext, useContext, useState, type ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { projectAlertsQuery } from "@/api/queries/alerts"
import { PodAlertsDrawer } from "@/components/alert-details"
import { Behavior } from "@/components/findings"
import { useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { isRefused } from "@/lib/status"
import { alertHealth, type Alert } from "@/model/alerts"
import { serviceTitle, type Service } from "@/model/service"
import { AttentionRow } from "@/components/attention-row"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"

/** What one service did, before "2 more". */
const SHOWN = 3

interface Suspect {
  key: string
  /** The service's name, or the replica's when it is of no service. */
  name: string
  workload?: Schemas.WorkloadRef | null
  alerts: Alert[]
}

/** `missed`: why some alerts are not here. Falco missing is no reason: nobody asked for it.
 * `failed`: the request itself failed. */
export function useSuspects(project: string): {
  suspects: Suspect[]
  missed: Schemas.Status[]
  failed: boolean
} {
  const { data, isError } = useQuery(projectAlertsQuery(project))
  const found = new Map<string, Suspect>()
  for (const alert of data?.items ?? []) {
    if (!alert.recent || alertHealth[alert.severity] !== "fail") continue
    const { workload, pod } = alert
    const name = workload?.name ?? pod ?? ""
    const key = `${workload?.kind ?? "Pod"}/${name}`
    const known = found.get(key)
    if (known) known.alerts.push(alert)
    else found.set(key, { key, name, workload, alerts: [alert] })
  }
  const error = data?.error && data.error.code !== 404 ? [data.error] : []
  // A kind of service the person may not list is said where the services are.
  const missed = [...error, ...(data?.errors ?? []).filter((e) => !isRefused(e))]
  return { suspects: [...found.values()], missed, failed: isError && !data }
}

/** Opens what a replica of no service did: it has no page. */
const ViewPod = createContext<(pod: string) => void>(() => undefined)

/** Holds that drawer above the views of the project: they, and the list of rows, are built again
 * while the page still reads. */
export function PodAlerts({ project, children }: { project: string; children: ReactNode }) {
  const [pod, setPod] = useState<string>()
  return (
    <ViewPod value={setPod}>
      {children}
      {pod === undefined ? null : (
        <PodAlertsDrawer project={project} pod={pod} onClose={() => setPod(undefined)} />
      )}
    </ViewPod>
  )
}

export function SuspectRow({
  project,
  suspect: { name, workload, alerts },
  services,
}: {
  project: string
  suspect: Suspect
  services: Service[]
}) {
  const t = useT()
  const view = useContext(ViewPod)
  const service = services.find((s) => s.kind === workload?.kind && s.name === workload.name)
  const rules = [...new Set(alerts.map(({ rule }) => rule))]
  return (
    <AttentionRow
      health="fail"
      title={t("findings.suspect", service ? serviceTitle(service) : name)}
      detail={
        <>
          {rules.slice(0, SHOWN).map((rule) => (
            <span key={rule} className="block">
              <Behavior rule={rule} />
            </span>
          ))}
          {rules.length > SHOWN ? t("common.more", rules.length - SHOWN) : null}
        </>
      }
    >
      {workload ? (
        <Link
          {...serviceLink(project, workload, { tab: "findings" })}
          className={buttonVariants({ variant: "outline", size: "sm" })}
        >
          {t("components.view")}
        </Link>
      ) : (
        <Button variant="outline" size="sm" onClick={() => view(name)}>
          {t("components.view")}
        </Button>
      )}
    </AttentionRow>
  )
}
