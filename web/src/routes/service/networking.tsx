import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"
import ClockIcon from "~icons/ph/clock"
import PlugsIcon from "~icons/ph/plugs"

import type { Schemas } from "@/api/client"
import { clusterQuery } from "@/api/queries"
import { useDraft } from "@/components/plan/draft"
import { usePlanner } from "@/components/plan/planner"
import { refusedAmong, RefusedKinds } from "@/components/refused"
import { useT } from "@/i18n"
import { stagedDomains } from "@/model/draft"
import { generatedHost } from "@/model/image-service"
import { hasNodePort } from "@/model/port-addresses"
import { endpointsOf, publicRoutesOf, type Network, type Service } from "@/model/service"
import { refusedPlaces } from "@/routes/project/data"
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

export function NetworkingTab({
  project,
  service,
  services,
  network,
  reachability,
  unreadable,
}: {
  project: string
  service: Service
  services: Service[]
  network: Network
  /** Absent when it was not read. */
  reachability?: Schemas.NetworkPolicyReachability
  unreadable: Schemas.Status[]
}) {
  const t = useT()
  const routes = publicRoutesOf(network, service)
  const endpoints = endpointsOf(network, service)
  const planner = usePlanner(project)
  const [adding, setAdding] = useState<string>()
  const managed = service.provenance.tool ?? undefined
  const staged = stagedDomains(
    useDraft()?.changes ?? [],
    { kind: service.kind, name: service.name },
    routes.map((r) => r.ingress),
  )
  const suffixes = useQuery(clusterQuery).data?.domains?.suffixes
  const add = () =>
    setAdding(
      generatedHost(service.name, project, suffixes, [
        ...routes.map((r) => r.host),
        ...staged.added.map((c) => c.hostname),
      ]),
    )
  const refusedRoutes = refusedAmong(unreadable, refusedPlaces.routes)
  const refusedEndpoints = refusedAmong(unreadable, refusedPlaces.endpoints)
  // A refused node read only matters to a service with a node port.
  const refusedNodes = hasNodePort(endpoints) ? refusedAmong(unreadable, refusedPlaces.nodes) : []

  const undecided = routes.length + staged.added.length === 0 && adding === undefined
  const noAddress =
    undecided &&
    endpoints.length === 0 &&
    refusedRoutes.length === 0 &&
    refusedEndpoints.length === 0
  const mine = reachability?.services.find((s) => s.service === service.id)
  const addressForm = (offerDomain: boolean) => (
    <PrivateAddressForm
      project={project}
      service={service}
      managed={managed}
      offerDomain={offerDomain}
      onDomain={add}
    />
  )

  return (
    <div className="flex flex-col gap-5">
      {noAddress ? (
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
              refused={refusedRoutes}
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
            refused={<RefusedKinds errors={[...refusedEndpoints, ...refusedNodes]} />}
            empty={
              refusedEndpoints.length > 0 ? null : (
                <Empty size="inline">
                  <EmptyMedia variant="glyph">
                    <PlugsIcon aria-hidden="true" />
                  </EmptyMedia>
                  <EmptyHeader>
                    <EmptyTitle>{t("net.privateEmpty", service.name)}</EmptyTitle>
                    <EmptyDescription>{t("net.privateEmptyBody")}</EmptyDescription>
                    {addressForm(undecided)}
                  </EmptyHeader>
                </Empty>
              )
            }
          />
        </>
      )}
      {reachability && mine ? (
        <Reachability
          project={project}
          service={service}
          services={services}
          reach={mine}
          policies={reachability.policies}
          plan={planner.plan}
        />
      ) : null}
      <RefusedKinds errors={refusedAmong(unreadable, refusedPlaces.policies)} />
      {planner.dialog}
    </div>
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
