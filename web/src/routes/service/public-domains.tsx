import { useState } from "react"
import PlusIcon from "~icons/ph/plus"

import { isUnread, type Schemas } from "@/api/client"
import { DnsHint } from "@/components/domain-setup"
import { EmptyLine } from "@/components/empty-page"
import { FilterField } from "@/components/filter-field"
import { useGate } from "@/components/gate"
import type { PlanAsk } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { RefusedKinds } from "@/components/refused"
import { useT } from "@/i18n"
import { domainEntries, filterDomains, plainFirst, type DomainEntry } from "@/model/domains"
import type { stagedDomains } from "@/model/draft"
import { isLongList } from "@/model/lists"
import { endpointsOf, publicRoutesOf, type Network, type Service } from "@/model/service"
import { HostDialog } from "@/routes/service/domain-form"
import { DomainRow, PendingDomain } from "@/routes/service/domain-row"
import { useDomainStates } from "@/routes/service/domain-states"
import { Managed } from "@/routes/service/managed"

import { Button } from "@zeabur-oss/design-system/components/button"
import { Card, CardBody } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"

interface Props {
  /** Whether the page is the open one: only then the domains are followed. */
  shown: boolean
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
  const { shown, project, service, network, staged, suffixes, refused, adding } = props
  const { onAdded, plan } = props
  const t = useT()
  const entries = domainEntries(publicRoutesOf(network, service))
  const listed = entries.length + staged.added.length
  const idle = listed === 0 && adding === undefined
  const states = useDomainStates(project, service, entries, shown && !idle)
  const { trace } = states
  const hint = (host: string) => (
    <DnsHint host={host} records={trace.data?.ingressRecords} suffixes={suffixes} />
  )
  if (idle && refused.length > 0) return <RefusedKinds errors={refused} />
  return (
    <div className="flex min-w-0 flex-col gap-3">
      <RefusedKinds errors={refused} />
      <Section
        id="net-public"
        title={t("net.publicTitle")}
        action={listed > 0 ? <AddButton {...props} inHeader /> : undefined}
      >
        <Card>
          {isUnread(trace) ? (
            <CardBody>
              <Problem error={trace.error} />
            </CardBody>
          ) : null}
          {listed === 0 ? <NoDomain {...props} /> : null}
          {listed > 0 ? <DomainList {...props} entries={entries} stateOf={states.of} /> : null}
        </Card>
      </Section>
      {adding === undefined ? null : (
        <HostDialog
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
      )}
    </div>
  )
}

function AddButton({
  project,
  service,
  network,
  onAdd,
  inHeader = false,
}: Props & { inHeader?: boolean }) {
  const t = useT()
  const gate = useGate(project, "changeDomains")
  const managed = service.provenance.tool ?? undefined
  const reachable = endpointsOf(network, service).length > 0
  const disabled = !reachable || managed !== undefined
  return (
    <Managed tool={managed} gate={gate}>
      {inHeader ? (
        <Button variant="secondary" disabled={disabled} onClick={onAdd}>
          <PlusIcon aria-hidden="true" />
          {t("net.addDomain")}
        </Button>
      ) : (
        <Button variant="secondary" disabled={disabled} onClick={onAdd}>
          {t("net.addDomain")}
        </Button>
      )}
    </Managed>
  )
}

function DomainList({
  project,
  service,
  network,
  staged,
  suffixes,
  entries,
  stateOf,
}: Props & {
  entries: DomainEntry[]
  stateOf: ReturnType<typeof useDomainStates>["of"]
}) {
  const t = useT()
  const [query, setQuery] = useState("")
  const long = isLongList(entries.length, 10)
  const shown = plainFirst(long ? filterDomains(entries, query) : entries)
  const shared = { project, service, network, staged, entries, suffixes }
  return (
    <>
      {long ? (
        <CardBody>
          <FilterField value={query} onChange={setQuery} label={t("net.filter")} />
        </CardBody>
      ) : null}
      <ul className="divide-y divide-rule" aria-label={t("net.publicTitle")}>
        {shown.length === 0 && entries.length > 0 ? (
          <li>
            <EmptyLine>{t("net.noMatch")}</EmptyLine>
          </li>
        ) : null}
        {shown.map((entry) => (
          <DomainRow key={entry.key} entry={entry} {...shared} {...stateOf(entry)} />
        ))}
        {staged.added.map((change) => (
          <PendingDomain key={change.hostname} edit={change} />
        ))}
      </ul>
    </>
  )
}

function NoDomain(props: Props) {
  const t = useT()
  const reachable = endpointsOf(props.network, props.service).length > 0
  return (
    <EmptyLine action={reachable ? <AddButton {...props} /> : null}>
      {reachable ? t("net.publicEmpty") : t("net.publicNeedsPrivate")}
    </EmptyLine>
  )
}
