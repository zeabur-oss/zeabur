// The addresses of a service as facts on its Overview: each domain with what is wrong with it,
// or who can reach a service without one, and the private addresses.
import type { UseQueryResult } from "@tanstack/react-query"
import { useState } from "react"
import PlusIcon from "~icons/ph/plus"

import type { Schemas } from "@/api/client"
import { CopyButton, More } from "@/components/bits"
import { DiagnosisBody } from "@/components/diagnoses"
import { Problem } from "@/components/problem"
import { Domain, RouteState, routeUrl } from "@/components/route-trace"
import { Explain, Fact } from "@/components/section"
import { StatusDot } from "@/components/status"
import { useSentence, useT } from "@/i18n"
import { addressesOf } from "@/model/address-reach"
import type { Overview } from "@/model/overview"
import { outside } from "@/model/port-addresses"
import { endpointsOf, isTask, type Network, type Service } from "@/model/service"
import type { ServicePlace } from "@/routes/search"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

type Route = Schemas.RouteTraceView
type OnTab = (place: ServicePlace) => void

const SHOWN = 3

interface Standing {
  waiting: Overview["waiting"]
  /** What is wrong with an address, by address. */
  problems: ReadonlyMap<string, Schemas.Diagnosis>
  /** The addresses only this browser cannot reach. */
  unreached: ReadonlySet<string>
}

export function Addresses({
  project,
  service,
  network,
  trace,
  onTab,
  ...standing
}: Standing & {
  project: string
  service: Service
  network: Network
  trace: UseQueryResult<Schemas.ServiceTrace>
  onTab: OnTab
}) {
  const t = useT()
  const [all, setAll] = useState(false)
  if (isTask(service.kind)) return null
  if (trace.isPending)
    return (
      <Fact label={t("overview.address")}>
        <Skeleton className="h-5 w-48" />
      </Fact>
    )
  if (trace.isError)
    return (
      <Fact label={t("overview.address")} tall>
        <div className="min-w-0 flex-1">
          <Problem error={trace.error} />
        </div>
      </Fact>
    )
  const { domains, privates } = addressesOf(trace.data.routes)
  const shown = all ? domains : domains.slice(0, SHOWN)
  const more = domains.length - shown.length
  return (
    <>
      {domains.length === 0 ? (
        <WithoutDomain
          service={service}
          open={endpointsOf(network, service).some(outside)}
          reachable={privates.length > 0}
          onTab={onTab}
        />
      ) : (
        <Fact label={t("overview.address")} tall>
          <div className="flex min-w-0 flex-1 flex-col gap-4">
            <ul className="flex min-w-0 flex-col gap-4">
              {shown.map((route) => (
                <li key={route.address}>
                  <DomainLine
                    project={project}
                    service={service}
                    route={route}
                    onTab={onTab}
                    {...standing}
                  />
                </li>
              ))}
            </ul>
            {more > 0 ? <More onClick={() => setAll(true)}>{t("common.more", more)}</More> : null}
          </div>
        </Fact>
      )}
      <PrivateAddresses routes={privates} />
    </>
  )
}

function DomainLine({
  project,
  service,
  route,
  waiting,
  problems,
  unreached,
  onTab,
}: Standing & { project: string; service: Service; route: Route; onTab: OnTab }) {
  const t = useT()
  const write = useSentence()
  const problem = problems.get(route.address)
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <span className="flex min-w-0 items-center gap-1.5 text-sm font-medium">
        <Domain route={route} />
        {route.address.includes("*") ? null : (
          <CopyButton value={routeUrl(route)} of={route.address} />
        )}
      </span>
      {problem ? (
        <>
          <p className="flex items-baseline gap-1.5">
            <StatusDot health={problem.severity} className="shrink-0" />
            <span className="min-w-0 break-words">{write(problem.cause)}</span>
          </p>
          <DiagnosisBody d={problem} service={service} project={project} route={route} />
        </>
      ) : (
        <RouteState
          route={route}
          troubled={false}
          waiting={waitingWords(t, waiting.get(route.address), service.name)}
          onSetup={() => onTab("networking")}
        />
      )}
      {!problem && unreached.has(route.address) ? (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5 text-secondary">
          <p className="min-w-0 flex-1 basis-60">
            {t("common.sentences", [t("browserCheck.unreachableHint"), t("browserCheck.scope")])}
          </p>
          <More onClick={() => onTab("networking")}>
            {t("verdict.reach.seeDetails")}
            <span className="sr-only"> {route.address}</span>
          </More>
        </div>
      ) : null}
    </div>
  )
}

function waitingWords(
  t: ReturnType<typeof useT>,
  waits: ReturnType<Overview["waiting"]["get"]>,
  name: string,
): string | undefined {
  if (waits === "cause") return t("trace.waiting", name)
  if (waits === "stopped") return t("trace.stopped", name)
  return waits === "noReplica" ? t("trace.noReplica") : undefined
}

/** Who can reach a service all the same. */
function WithoutDomain({
  service,
  open,
  reachable,
  onTab,
}: {
  service: Service
  /** One of its ports is open to the internet. */
  open: boolean
  /** It has a private address. */
  reachable: boolean
  onTab: OnTab
}) {
  const t = useT()
  if (!open && !reachable)
    return (
      <Fact label={t("overview.whoReaches")} tall>
        <span className="flex min-w-0 flex-col gap-1">
          {t("overview.nobody")}
          <span className="text-secondary">{t("net.noneBody")}</span>
        </span>
      </Fact>
    )
  return (
    <Fact
      label={t("overview.whoReaches")}
      action={
        open ? (
          <More onClick={() => onTab("networking")}>{t("tab.networking")}</More>
        ) : service.role === "data" ? undefined : (
          <Button variant="outline" size="sm" onClick={() => onTab("networking")}>
            <PlusIcon aria-hidden="true" data-icon="inline-start" />
            {t("net.addDomain")}
          </Button>
        )
      }
    >
      {t(open ? "addr.internet" : "overview.clusterOnly")}
    </Fact>
  )
}

/** The addresses other services use. */
function PrivateAddresses({ routes }: { routes: Route[] }) {
  const t = useT()
  const [all, setAll] = useState(false)
  if (routes.length === 0) return null
  const shown = all ? routes : routes.slice(0, SHOWN)
  const more = routes.length - shown.length
  return (
    <Fact
      label={<Explain means={t("explain.privateAddress")}>{t("trace.step.service")}</Explain>}
      tall={routes.length > 1}
    >
      <span className="flex min-w-0 flex-1 flex-col gap-1">
        {shown.map((route) => (
          <span key={route.address} className="flex min-w-0 items-center gap-1.5">
            <span className="truncate font-mono text-xs" translate="no" title={route.address}>
              {route.address}
            </span>
            <CopyButton value={route.address} of={route.address} />
          </span>
        ))}
        {more > 0 ? <More onClick={() => setAll(true)}>{t("common.more", more)}</More> : null}
      </span>
    </Fact>
  )
}
