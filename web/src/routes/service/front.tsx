// What people open a service for: its address, or who can reach it, or when it runs.
import type { UseQueryResult } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import PlusIcon from "~icons/ph/plus"

import type { Schemas } from "@/api/client"
import { CopyButton, More } from "@/components/bits"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { Domain, RouteState, routeUrl } from "@/components/route-trace"
import { Explain, Fact, FoldedRows } from "@/components/section"
import { useT } from "@/i18n"
import { addressesOf } from "@/model/address-reach"
import type { Overview } from "@/model/overview"
import { outside } from "@/model/port-addresses"
import { endpointsOf, isTask, type Network, type Service } from "@/model/service"
import type { ServicePlace } from "@/routes/search"
import { TaskActions, TaskWhen } from "@/routes/service/task-runs"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"

type Route = Schemas.RouteTraceView

const MORE_DOMAINS = 2
const PRIVATE_SHOWN = 3

export function Front({
  project,
  service,
  network,
  trace,
  waiting,
  troubled,
  onTab,
}: {
  project: string
  service: Service
  network: Network
  trace: UseQueryResult<Schemas.ServiceTrace>
  waiting: Overview["waiting"]
  /** The addresses under "Needs attention". */
  troubled: ReadonlySet<string>
  onTab: (place: ServicePlace) => void
}) {
  const t = useT()
  if (service.schedule)
    return (
      <Lead
        label={t("tasks.schedule")}
        value={<TaskWhen schedule={service.schedule} />}
        action={<TaskActions project={project} service={service} />}
      />
    )
  if (isTask(service.kind)) return null
  if (trace.isPending)
    return (
      <div className="px-5 py-5">
        <LoadingRows label={t("common.loading")} rows={1} />
      </div>
    )
  if (trace.isError)
    return (
      <div className="px-5 py-4">
        <Problem error={trace.error} />
      </div>
    )
  const { domains, privates } = addressesOf(trace.data.routes)
  const [first, ...rest] = domains
  if (!first)
    return (
      <Closed
        service={service}
        open={endpointsOf(network, service).some(outside)}
        reachable={privates.length > 0}
        onTab={onTab}
      />
    )
  return (
    <Domains
      service={service}
      first={first}
      rest={rest}
      waiting={waiting}
      troubled={troubled}
      onTab={onTab}
    />
  )
}

function Lead({
  label,
  value,
  action,
  children,
}: {
  label: ReactNode
  value: ReactNode
  action?: ReactNode
  /** Under the value: how it stands. */
  children?: ReactNode
}) {
  return (
    <div className="flex flex-wrap items-center gap-x-5 gap-y-3 px-5 py-5">
      <div className="flex min-w-0 flex-1 basis-60 flex-col gap-1">
        <p className="type-body text-secondary">{label}</p>
        <div className="type-name font-medium text-main">{value}</div>
        {children}
      </div>
      {action ? <div className="flex shrink-0 items-center gap-2">{action}</div> : null}
    </div>
  )
}

/** A service without a domain: who can reach it all the same. */
function Closed({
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
  onTab: (place: ServicePlace) => void
}) {
  const t = useT()
  if (!open && !reachable)
    return (
      <Lead label={t("overview.whoReaches")} value={t("overview.nobody")}>
        <p className="type-body text-secondary">{t("net.noneBody")}</p>
      </Lead>
    )
  return (
    <Lead
      label={t("overview.whoReaches")}
      value={t(open ? "addr.internet" : "overview.clusterOnly")}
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
    />
  )
}

function Domains({
  service,
  first,
  rest,
  waiting,
  troubled,
  onTab,
}: {
  service: Service
  first: Route
  rest: Route[]
  waiting: Overview["waiting"]
  /** The addresses under "Needs attention". */
  troubled: ReadonlySet<string>
  onTab: (place: ServicePlace) => void
}) {
  const t = useT()
  const state = (route: Route) => (
    <RouteState
      route={route}
      troubled={troubled.has(route.address)}
      waiting={waitingWords(t, waiting.get(route.address), service.name)}
      onSetup={() => onTab("networking")}
    />
  )
  const broken =
    first.status === "failed" || first.domain?.setup === "invalid" || waiting.has(first.address)
  const wildcard = first.address.includes("*")
  return (
    <>
      <Lead
        label={t("overview.address")}
        value={<Domain route={first} />}
        action={
          wildcard ? undefined : (
            <>
              {broken ? null : (
                <a
                  href={routeUrl(first)}
                  target="_blank"
                  rel="noreferrer noopener"
                  className={buttonVariants({ size: "sm" })}
                >
                  <ArrowSquareOutIcon aria-hidden="true" data-icon="inline-start" />
                  {t("overview.openSite")}
                  <span className="sr-only"> {t("common.newTab")}</span>
                </a>
              )}
              <CopyButton value={routeUrl(first)} />
            </>
          )
        }
      >
        {state(first)}
      </Lead>
      <FoldedRows items={rest} limit={MORE_DOMAINS} keyOf={(route) => route.address}>
        {(route) => (
          <div className="flex min-w-0 flex-col gap-1 px-5 py-3 text-sm">
            <Domain route={route} />
            {state(route)}
          </div>
        )}
      </FoldedRows>
    </>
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

/** The addresses other services use. */
export function PrivateAddresses({ routes }: { routes: Route[] }) {
  const t = useT()
  const [all, setAll] = useState(false)
  const { privates } = addressesOf(routes)
  if (privates.length === 0) return null
  const shown = all ? privates : privates.slice(0, PRIVATE_SHOWN)
  const more = privates.length - shown.length
  return (
    <Fact label={<Explain means={t("explain.privateAddress")}>{t("trace.step.service")}</Explain>}>
      <span className="flex min-w-0 flex-1 flex-col gap-1">
        {shown.map((route) => (
          <span key={route.address} className="flex min-w-0 items-center gap-1.5">
            <span className="truncate font-mono text-xs" translate="no" title={route.address}>
              {route.address}
            </span>
            <CopyButton value={route.address} />
          </span>
        ))}
        {more > 0 ? <More onClick={() => setAll(true)}>{t("common.more", more)}</More> : null}
      </span>
    </Fact>
  )
}
