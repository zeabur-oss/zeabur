import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"
import GlobeIcon from "~icons/ph/globe"
import PlusIcon from "~icons/ph/plus"

import type { Schemas } from "@/api/client"
import { traceQuery } from "@/api/queries"
import { checkFromBrowser } from "@/components/browser-check"
import { DnsHint } from "@/components/domain-setup"
import { FilterField } from "@/components/filter-field"
import { useGate } from "@/components/gate"
import type { PlanAsk } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { RefusedKinds } from "@/components/refused"
import { hasTls } from "@/components/route-trace"
import { useT } from "@/i18n"
import {
  domainEntries,
  filterDomains,
  plainFirst,
  traceOf,
  type DomainEntry,
} from "@/model/domains"
import type { stagedDomains } from "@/model/draft"
import { isLongList } from "@/model/lists"
import { overviewOf } from "@/model/overview"
import { endpointsOf, publicRoutesOf, type Network, type Service } from "@/model/service"
import { Group } from "@/routes/service/group"
import { HostForm } from "@/routes/service/domain-form"
import { AddedDomain, DomainRow } from "@/routes/service/domain-row"
import { Managed } from "@/routes/service/managed"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"

type Route = Schemas.RouteTraceView

/** What the address waits for in the service, by the rule Overview uses. */
const waitingOf = (service: Service, route: Route) =>
  overviewOf(
    {
      diagnoses: service.diagnoses,
      stopped: service.replicas?.desired === 0,
      replicas: service.replicas,
    },
    undefined,
    [route],
    [],
  ).waiting.get(route.address)

/** The domain whose DNS block is open: the one the person chose, else the first without a
 * record. */
function openOf(chosen: string | undefined, entries: DomainEntry[], routes: Route[]) {
  if (chosen === "" || (chosen && entries.some((e) => e.host === chosen))) return chosen
  return entries.find((e) =>
    routes.some((r) => r.address === e.host && r.domain?.dns === "missing"),
  )?.host
}

/** The domains' states, which one's DNS block is open, and checking one again. */
function useDomainStates(project: string, service: Service, entries: DomainEntry[], on: boolean) {
  const [chosen, setChosen] = useState<string>()
  const [checking, setChecking] = useState<string>()
  const trace = useQuery({ ...traceQuery(project, service.kind, service.name), enabled: on })
  const routes = trace.data?.routes.filter((r) => r.kind === "domain") ?? []
  const open = openOf(chosen, entries, routes)
  const check = async (host: string) => {
    const route = routes.find((r) => r.address === host)
    // The block stays open to say that the record was found.
    if (host === open) setChosen(host)
    if (route) checkFromBrowser(host, hasTls(route))
    setChecking(host)
    await trace.refetch()
    setChecking(undefined)
  }
  return {
    trace,
    choose: setChosen,
    of: ({ host, ingress }: DomainEntry) => {
      const route = traceOf(routes, { host, ingress })
      return {
        route,
        waiting: route && waitingOf(service, route),
        loading: trace.isPending,
        checkedAt: trace.dataUpdatedAt,
        checking: host !== undefined && checking === host,
        onCheck: (name: string) => void check(name),
        dnsOpen: host !== undefined && open === host,
        onDns: (next: boolean) => setChosen(next ? host : ""),
      }
    },
  }
}

interface Props {
  project: string
  service: Service
  network: Network
  staged: ReturnType<typeof stagedDomains>
  suffixes?: string[]
  /** Why the routes could not be read. */
  refused: Schemas.Status[]
  /** The host the form starts with, while it is open. */
  adding?: string
  onAdd: () => void
  /** The form closed. */
  onAdded: () => void
  plan: (ask: PlanAsk) => boolean
}

export function PublicDomains(props: Props) {
  const { project, service, network, staged, suffixes, refused, adding, onAdded, plan } = props
  const t = useT()
  const entries = domainEntries(publicRoutesOf(network, service))
  const listed = entries.length + staged.added.length
  const idle = listed === 0 && adding === undefined
  const states = useDomainStates(project, service, entries, entries.length > 0 || !idle)
  const { trace } = states
  const hint = (host: string) => (
    <DnsHint host={host} records={trace.data?.ingressRecords ?? []} suffixes={suffixes} />
  )
  if (idle && refused.length > 0) return <RefusedKinds errors={refused} />
  return (
    <div className="flex min-w-0 flex-col gap-3">
      <RefusedKinds errors={refused} />
      <Group
        id="net-public"
        title={t("net.publicTitle")}
        count={listed > 0 ? listed : undefined}
        action={listed > 0 ? <AddButton {...props} inHeader /> : undefined}
      >
        {adding === undefined ? null : (
          <div className="px-4 py-4">
            <HostForm
              value={adding}
              hint={hint}
              choices={project}
              onCancel={onAdded}
              onReview={(host, choice) => {
                const workload = { kind: service.kind, name: service.name }
                plan({
                  title: t("title.addDomain", host),
                  changes: [{ op: "addDomain", workload, hostname: host, ...choice }],
                })
                states.choose(host)
                onAdded()
              }}
            />
          </div>
        )}
        {trace.isError ? (
          <div className="px-4 py-4">
            <Problem error={trace.error} />
          </div>
        ) : null}
        {idle ? <NoDomain {...props} /> : null}
        {listed > 0 ? (
          <DomainList {...props} entries={entries} hint={hint} stateOf={states.of} />
        ) : null}
      </Group>
    </div>
  )
}

function AddButton({
  project,
  service,
  network,
  adding,
  onAdd,
  inHeader = false,
}: Props & { inHeader?: boolean }) {
  const t = useT()
  const gate = useGate(project, "changeDomains")
  const managed = service.provenance.tool ?? undefined
  const reachable = endpointsOf(network, service).length > 0
  return (
    <Managed tool={managed} gate={gate}>
      <Button
        variant={inHeader ? "ghost" : "outline"}
        size={inHeader ? "xs" : "sm"}
        className={inHeader ? "-my-1" : undefined}
        disabled={!reachable || managed !== undefined || adding !== undefined}
        onClick={onAdd}
      >
        <PlusIcon aria-hidden="true" data-icon="inline-start" />
        {t("net.addDomain")}
      </Button>
    </Managed>
  )
}

function DomainList({
  project,
  service,
  network,
  staged,
  suffixes,
  plan,
  entries,
  hint,
  stateOf,
}: Props & {
  entries: DomainEntry[]
  hint: (host: string) => ReactNode
  stateOf: ReturnType<typeof useDomainStates>["of"]
}) {
  const t = useT()
  const gate = useGate(project, "changeDomains")
  const [query, setQuery] = useState("")
  const long = isLongList(entries.length, 10)
  const shown = plainFirst(long ? filterDomains(entries, query) : entries)
  const shared = { project, service, network, staged, gate, plan, hint, suffixes }
  return (
    <>
      {long ? (
        <div className="px-4 py-3">
          <FilterField value={query} onChange={setQuery} label={t("net.filter")} />
        </div>
      ) : null}
      <ul className="divide-y divide-main" aria-label={t("net.publicTitle")}>
        {shown.length === 0 && entries.length > 0 ? (
          <li className="px-4 py-3 type-body text-secondary">{t("net.noMatch")}</li>
        ) : null}
        {shown.map((entry) => (
          <DomainRow key={entry.key} entry={entry} {...shared} {...stateOf(entry)} />
        ))}
        {staged.added.map((change) => (
          <AddedDomain key={change.hostname} change={change} />
        ))}
      </ul>
    </>
  )
}

function NoDomain(props: Props) {
  const { service, network } = props
  const t = useT()
  const reachable = endpointsOf(network, service).length > 0
  return (
    <Empty size="inline">
      <EmptyMedia variant="glyph">
        <GlobeIcon aria-hidden="true" />
      </EmptyMedia>
      <EmptyHeader>
        <EmptyTitle>{t("net.publicEmpty", service.name)}</EmptyTitle>
        <EmptyDescription>
          {reachable ? t("net.publicEmptyBody") : t("net.publicNeedsPrivate")}
        </EmptyDescription>
      </EmptyHeader>
      {reachable ? (
        <EmptyContent>
          <AddButton {...props} />
        </EmptyContent>
      ) : null}
    </Empty>
  )
}
