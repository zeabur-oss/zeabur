import { useQuery } from "@tanstack/react-query"
import { getRouteApi } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import ClockIcon from "~icons/ph/clock"
import PlugsIcon from "~icons/ph/plugs"

import type { Schemas } from "@/api/client"
import { clusterQuery } from "@/api/queries"
import { useDraft } from "@/components/plan/draft"
import { usePlanner } from "@/components/plan/planner"
import { refusedAmong, RefusedKinds } from "@/components/refused"
import { useT } from "@/i18n"
import { domainEntries, entryAt } from "@/model/domains"
import { stagedDomains } from "@/model/draft"
import { generatedHost } from "@/model/image-service"
import { hasNodePort } from "@/model/port-addresses"
import { endpointsOf, publicRoutesOf, type Network, type Service } from "@/model/service"
import { refusedPlaces } from "@/routes/project/data"
import { DomainPage } from "@/routes/service/domain-page"
import { PrivateAddressForm } from "@/routes/service/private-address-form"
import { PublicDomains } from "@/routes/service/public-domains"
import { Reachability } from "@/routes/service/reachability"
import { ServiceAddresses } from "@/routes/service/service-addresses"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"

const page = getRouteApi("/projects/$project/services/$kind/$name")

interface Props {
  project: string
  service: Service
  services: Service[]
  network: Network
  /** Absent when it was not read. */
  reachability?: Schemas.NetworkPolicyReachability
  unreadable: Schemas.Status[]
}

/** The page of the domain that the address names, else everything the tab lists. */
export function NetworkingTab(props: Props) {
  const { project, service, network } = props
  const place = page.useSearch({ select: ({ domain, route }) => ({ domain, route }) })
  const suffixes = useQuery(clusterQuery).data?.domains?.suffixes
  const routes = publicRoutesOf(network, service)
  const staged = stagedDomains(
    useDraft()?.changes ?? [],
    { kind: service.kind, name: service.name },
    routes.map((r) => r.ingress),
  )
  const opened = entryAt(domainEntries(routes), place.domain, place.route)
  if (!opened) return <Everything {...props} staged={staged} suffixes={suffixes} />
  return (
    <DomainPage
      key={opened.key}
      project={project}
      service={service}
      network={network}
      entry={opened}
      staged={staged}
      suffixes={suffixes}
    />
  )
}

type Staged = ReturnType<typeof stagedDomains>

function Everything(props: Props & { staged: Staged; suffixes?: string[] }) {
  const { project, service, network, unreadable, staged, suffixes } = props
  const planner = usePlanner(project)
  const [adding, setAdding] = useState<string>()
  const routes = publicRoutesOf(network, service)
  const endpoints = endpointsOf(network, service)
  const refused = refusedAddresses(unreadable, endpoints)
  const undecided = routes.length + staged.added.length === 0 && adding === undefined
  const add = () =>
    setAdding(
      generatedHost(service.name, project, suffixes, [
        ...routes.map((r) => r.host),
        ...staged.added.map((c) => c.hostname),
      ]),
    )
  const addressForm = (offerDomain: boolean) => (
    <PrivateAddressForm
      project={project}
      service={service}
      managed={service.provenance.tool ?? undefined}
      offerDomain={offerDomain}
      onDomain={add}
    />
  )

  return (
    <div className="flex flex-col gap-5">
      {undecided && endpoints.length === 0 && !refused.any ? (
        <NoAddress service={service}>{addressForm(true)}</NoAddress>
      ) : (
        <>
          {service.dataStore && undecided ? null : (
            <PublicDomains
              project={project}
              service={service}
              network={network}
              staged={staged}
              suffixes={suffixes}
              refused={refused.routes}
              adding={adding}
              onAdd={add}
              onAdded={() => setAdding(undefined)}
              plan={planner.plan}
            />
          )}
          <ServiceAddresses
            project={project}
            service={service}
            endpoints={endpoints}
            plan={planner.plan}
            refused={<RefusedKinds errors={[...refused.endpoints, ...refused.nodes]} />}
            empty={
              refused.endpoints.length > 0 ? null : (
                <NoPrivateAddress service={service}>{addressForm(undecided)}</NoPrivateAddress>
              )
            }
          />
        </>
      )}
      <Reach {...props} plan={planner.plan} />
      <RefusedKinds errors={refusedAmong(unreadable, refusedPlaces.policies)} />
      {planner.dialog}
    </div>
  )
}

function Reach({
  project,
  service,
  services,
  reachability,
  plan,
}: Props & { plan: ReturnType<typeof usePlanner>["plan"] }) {
  const mine = reachability?.services.find((s) => s.service === service.id)
  if (!reachability || !mine) return null
  return (
    <Reachability
      project={project}
      service={service}
      services={services}
      reach={mine}
      policies={reachability.policies}
      plan={plan}
    />
  )
}

function refusedAddresses(unreadable: Schemas.Status[], endpoints: ReturnType<typeof endpointsOf>) {
  const routes = refusedAmong(unreadable, refusedPlaces.routes)
  const refused = refusedAmong(unreadable, refusedPlaces.endpoints)
  return {
    any: routes.length + refused.length > 0,
    routes,
    endpoints: refused,
    // A refused node read only matters to a service with a node port.
    nodes: hasNodePort(endpoints) ? refusedAmong(unreadable, refusedPlaces.nodes) : [],
  }
}

function NoPrivateAddress({ service, children }: { service: Service; children: ReactNode }) {
  const t = useT()
  return (
    <Empty size="inline">
      <EmptyMedia variant="glyph">
        <PlugsIcon aria-hidden="true" />
      </EmptyMedia>
      <EmptyHeader>
        <EmptyTitle>{t("net.privateEmpty", service.name)}</EmptyTitle>
        <EmptyDescription>{t("net.privateEmptyBody")}</EmptyDescription>
        {children}
      </EmptyHeader>
    </Empty>
  )
}

/** A service nothing connects to: a scheduled one needs no address, any other can get one. */
function NoAddress({ service, children }: { service: Service; children: ReactNode }) {
  const t = useT()
  const scheduled = service.kind === "CronJob" || service.kind === "Job"
  return (
    <Empty variant="outline" size="inline">
      <EmptyMedia variant="glyph">
        {scheduled ? <ClockIcon aria-hidden="true" /> : <PlugsIcon aria-hidden="true" />}
      </EmptyMedia>
      <EmptyHeader>
        <EmptyTitle>
          {scheduled ? t("net.scheduledTitle", service.name) : t("net.noneTitle", service.name)}
        </EmptyTitle>
        <EmptyDescription>
          {scheduled ? t("net.scheduledBody") : t("net.noneBody")}
        </EmptyDescription>
        {scheduled ? null : children}
      </EmptyHeader>
    </Empty>
  )
}
