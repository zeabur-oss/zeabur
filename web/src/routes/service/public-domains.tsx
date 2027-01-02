import { useRef, useState } from "react"
import PlusIcon from "~icons/ph/plus"

import { isUnread, type Schemas } from "@/api/client"
import { EmptyLine } from "@/components/empty-page"
import { DnsHint } from "@/components/domain-setup"
import { FilterField } from "@/components/filter-field"
import { useGate } from "@/components/gate"
import { useDeploy } from "@/components/plan/deploy"
import { Problem } from "@/components/problem"
import { RefusedKinds } from "@/components/refused"
import { useT } from "@/i18n"
import { domainEntries, filterDomains, plainFirst, type DomainEntry } from "@/model/domains"
import type { stagedDomains } from "@/model/draft"
import { isLongList } from "@/model/lists"
import { endpointsOf, publicRoutesOf, type Network, type Service } from "@/model/service"
import { Group, GroupAction, GroupRow } from "@/components/group"
import { HostDialog } from "@/routes/service/domain-form"
import { DomainRow } from "@/routes/service/domain-row"
import { useDomainStates } from "@/routes/service/domain-states"
import { Managed } from "@/routes/service/managed"
import { Button } from "@zeabur-oss/design-system/components/button"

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
}

export function PublicDomains(props: Props) {
  const { shown, project, service, network, suffixes, refused, adding } = props
  const { onAdded } = props
  const t = useT()
  const entries = domainEntries(publicRoutesOf(network, service))
  const listed = entries.length
  const idle = listed === 0 && adding === undefined
  const states = useDomainStates(project, service, entries, shown && !idle)
  const { trace } = states
  const added = useRef("")
  const { deploy, deploying, refusal, dialog } = useDeploy(project, () => {
    states.choose(added.current)
    onAdded()
  })
  const hint = (host: string) => (
    <DnsHint host={host} records={trace.data?.ingressRecords} suffixes={suffixes} />
  )
  if (idle && refused.length > 0) return <RefusedKinds errors={refused} />
  return (
    <div className="flex min-w-0 flex-col gap-3">
      <RefusedKinds errors={refused} />
      <Group
        id="net-public"
        title={t("net.publicTitle")}
        action={listed > 0 ? <AddButton {...props} inHeader /> : undefined}
      >
        {isUnread(trace) ? (
          <div className="px-4 py-2.5">
            <Problem error={trace.error} />
          </div>
        ) : null}
        {listed === 0 ? <NoDomain {...props} /> : null}
        {listed > 0 ? <DomainList {...props} entries={entries} stateOf={states.of} /> : null}
      </Group>
      {adding === undefined ? null : (
        <HostDialog
          value={adding}
          hint={hint}
          publish={{ project, deploying, refusal }}
          onCancel={onAdded}
          onReview={(host, route, yaml) => {
            const workload = { kind: service.kind, name: service.name }
            added.current = host
            void deploy({
              title: t("title.makePublic", service.name),
              changes: [{ op: "addDomain", workload, hostname: host, route }],
              says: ["makesPublic"],
              yaml,
            })
          }}
        />
      )}
      {dialog}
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
        <GroupAction disabled={disabled} onClick={onAdd}>
          <PlusIcon aria-hidden="true" className="size-3.5" />
          {t("net.addDomain")}
        </GroupAction>
      ) : (
        <Button variant="secondary" size="sm" disabled={disabled} onClick={onAdd}>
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
        <div className="px-4 py-3">
          <FilterField value={query} onChange={setQuery} label={t("net.filter")} />
        </div>
      ) : null}
      <ul className="divide-y divide-main" aria-label={t("net.publicTitle")}>
        {shown.length === 0 && entries.length > 0 ? (
          <li>
            <EmptyLine>{t("net.noMatch")}</EmptyLine>
          </li>
        ) : null}
        {shown.map((entry) => (
          <DomainRow key={entry.key} entry={entry} {...shared} {...stateOf(entry)} />
        ))}
      </ul>
    </>
  )
}

function NoDomain(props: Props) {
  const t = useT()
  const reachable = endpointsOf(props.network, props.service).length > 0
  return (
    <GroupRow
      title={
        <span className="font-normal text-secondary">
          {reachable ? t("net.publicEmpty") : t("net.publicNeedsPrivate")}
        </span>
      }
    >
      {reachable ? <AddButton {...props} /> : null}
    </GroupRow>
  )
}
