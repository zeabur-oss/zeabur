// The domains of a service on its Overview: one line each, with what is wrong in a few words.
import type { UseQueryResult } from "@tanstack/react-query"
import { getRouteApi } from "@tanstack/react-router"
import { useState } from "react"
import ArrowUpRightIcon from "~icons/ph/arrow-up-right"

import { isUnread, type Schemas } from "@/api/client"
import { CopyButton, More } from "@/components/bits"
import { FactValue, LineButton, OverviewFact } from "@/components/overview-card"
import { routeUrl, useAddressState } from "@/components/route-trace"
import { StatusDot } from "@/components/status"
import { useSentence, useT } from "@/i18n"
import { addressesOf } from "@/model/address-reach"
import type { Overview } from "@/model/overview"
import type { ServicePlace } from "@/routes/search"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

type Route = Schemas.RouteTraceView
type OnTab = (place: ServicePlace) => void

const page = getRouteApi("/projects/$project/services/$kind/$name")

const SHOWN = 3

interface Standing {
  service: string
  waiting: Overview["waiting"]
  /** What is wrong with a domain, by address. */
  problems: ReadonlyMap<string, Schemas.Diagnosis>
  onTab: OnTab
}

export function Domains({
  trace,
  expected,
  ...standing
}: Standing & {
  trace: UseQueryResult<Schemas.ServiceTrace>
  /** A route names the service, so there is a domain to wait for. */
  expected: boolean
}) {
  const t = useT()
  const [all, setAll] = useState(false)
  const label = t("common.domains")
  if (trace.isPending)
    return expected ? (
      <OverviewFact label={label}>
        <FactValue>
          <Skeleton className="h-5 w-48" />
        </FactValue>
      </OverviewFact>
    ) : null
  if (isUnread(trace))
    return (
      <OverviewFact label={label}>
        <LineButton onClick={() => standing.onTab("networking")}>
          <StatusDot health="warn" />
          {t("overview.domainsFailed")}
        </LineButton>
      </OverviewFact>
    )
  const { domains } = addressesOf(trace.data.routes)
  if (domains.length === 0) return null
  const shown = all ? domains : domains.slice(0, SHOWN)
  const more = domains.length - shown.length
  return (
    <OverviewFact label={label}>
      <ul className="flex max-w-full min-w-0 flex-col gap-0.5">
        {shown.map((route) => (
          <DomainLine key={route.address} route={route} {...standing} />
        ))}
      </ul>
      {more > 0 ? <More onClick={() => setAll(true)}>{t("common.more", more)}</More> : null}
    </OverviewFact>
  )
}

function DomainLine({ route, service, waiting, problems }: Standing & { route: Route }) {
  const t = useT()
  const navigate = page.useNavigate()
  const words = waitingWords(t, waiting.get(route.address), service)
  const { ref, said } = useAddressState(route, words)
  const problem = problems.get(route.address)
  const fine = said?.health === "ok"
  return (
    <li ref={ref} className="flex min-w-0 items-center gap-2">
      <StatusDot health={fine && problem ? problem.severity : (said?.health ?? "idle")} />
      <div className="flex min-w-0 flex-col items-start @2xl:flex-row @2xl:items-center @2xl:gap-2">
        <HostLink route={route} />
        <Wrong
          address={route.address}
          text={fine ? undefined : said?.text}
          problem={problem}
          onOpen={() =>
            void navigate({ search: { tab: "networking", domain: route.address }, hash: "" })
          }
        />
      </div>
      {route.address.includes("*") ? null : (
        <CopyButton value={routeUrl(route)} of={route.address} />
      )}
    </li>
  )
}

/** What is wrong with a domain, in the state's few words when it has them. */
function Wrong({
  address,
  text,
  problem,
  onOpen,
}: {
  address: string
  text?: string
  problem?: Schemas.Diagnosis
  onOpen: () => void
}) {
  const write = useSentence()
  const words = text ?? (problem && write(problem.cause))
  if (!words) return null
  return (
    <div role="status">
      <LineButton onClick={onOpen}>
        <span className="min-w-0 text-secondary">
          {words}
          <span className="sr-only"> {address}</span>
        </span>
      </LineButton>
    </div>
  )
}

/** The name opens the site. A wildcard opens nothing. */
function HostLink({ route }: { route: Route }) {
  const t = useT()
  const name = (
    <span className="min-w-0 wrap-anywhere" translate="no">
      {route.address}
    </span>
  )
  if (route.address.includes("*")) return <span className="py-1 text-sm text-main">{name}</span>
  return (
    <a
      href={routeUrl(route)}
      target="_blank"
      rel="noreferrer noopener"
      className="flex min-w-0 items-center gap-1.5 rounded-sm py-1 text-sm text-main hover:underline"
    >
      {name}
      <ArrowUpRightIcon aria-hidden="true" className="size-3.5 shrink-0 text-secondary" />
      <span className="sr-only"> {t("common.newTab")}</span>
    </a>
  )
}

export function waitingWords(
  t: ReturnType<typeof useT>,
  waits: ReturnType<Overview["waiting"]["get"]>,
  name: string,
): string | undefined {
  if (waits === "cause") return t("trace.waiting", name)
  if (waits === "stopped") return t("trace.stopped", name)
  return waits === "noReplica" ? t("trace.noReplica") : undefined
}
