import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { Ago } from "@/components/bits"
import { fixLead } from "@/components/origin"
import { Entry } from "@/components/section"
import { useSentence, useT } from "@/i18n"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { serviceLink } from "@/lib/place"
import { groupIncidents, serviceKey as key, type IncidentGroup } from "@/model/incidents"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"

export type Incident = Schemas.Incident
type Affected = Schemas.AffectedService

/** The services an incident takes down, as `project/Kind/name`. */
export const takenDown = (incidents: readonly Incident[]) =>
  new Set(incidents.flatMap((i) => i.services.map(key)))

export const isTakenDown = (
  down: ReadonlySet<string>,
  project: string,
  service: { kind: string; name: string },
) => down.has(key({ project, kind: service.kind, name: service.name }))

/** Up to this many services are named in the row; more go behind a disclosure. */
const NAMED = 3

/** One cause in the cluster, once, with what it takes down under it. */
export function IncidentRow({
  incident,
  showProject = true,
}: {
  incident: Incident
  showProject?: boolean
}) {
  const [group] = groupIncidents([incident])
  return group ? <IncidentGroupRow group={group} showProject={showProject} /> : null
}

function IncidentGroupRow({
  group,
  showProject = true,
}: {
  group: IncidentGroup
  showProject?: boolean
}) {
  return (
    <li className="border-t border-rule first:border-t-0">
      <IncidentEntry group={group} showProject={showProject} />
    </li>
  )
}

export function IncidentEntry({
  group,
  showProject = true,
}: {
  group: IncidentGroup
  showProject?: boolean
}) {
  const t = useT()
  const write = useSentence()
  const first = group.incidents[0]
  if (!first) return null
  const count = group.incidents.length
  const many = count > 1
  const words =
    first.cause.params?.status === "Unknown"
      ? "incident.nodesNotReporting"
      : "incident.nodesNotReady"
  const since = group.incidents.flatMap((i) => i.startedAt ?? []).toSorted()[0]
  return (
    <Entry
      health="fail"
      title={many ? t(words, count) : write(first.cause)}
      action={
        <span className="flex items-center gap-3 type-meta text-secondary">
          {since ? <Ago iso={since} /> : null}
          <IncidentPlace incident={first} />
        </span>
      }
    >
      <span className="type-meta text-muted-foreground">
        {fixLead(t, first.fault.fixer)}
        {many ? t("incident.nodesNotReady.fix") : write(first.fix)}
      </span>
      {many ? (
        <Members
          label={t("cluster.showMembers", count)}
          items={group.incidents.map((i) => ({
            key: i.id,
            node: <span translate="no">{i.cause.params?.node ?? i.id}</span>,
            note: i.startedAt ? <Ago iso={i.startedAt} /> : null,
          }))}
        />
      ) : null}
      <IncidentReach group={group} showProject={showProject} />
    </Entry>
  )
}

function IncidentPlace({ incident }: { incident: Incident }) {
  const t = useT()
  const className = buttonVariants({ variant: "outline", size: "sm" })
  return incident.kind === "nodeNotReady" ? (
    <Link to="/cluster" hash="cluster-nodes" className={className}>
      {t("cluster.nodes")}
    </Link>
  ) : (
    <Link to="/cluster/components" className={className}>
      {t("settings.components")}
    </Link>
  )
}

/** The services and domains it takes down: a few by name, more behind a disclosure. */
function IncidentReach({ group, showProject }: { group: IncidentGroup; showProject: boolean }) {
  const t = useT()
  const { services } = group
  if (services.length === 0) return null
  const domains = group.domains > 0 ? t("incident.domains", group.domains) : undefined
  const link = (s: Affected) => (
    <Link {...serviceLink(s.project, s)} className="text-foreground hover:underline" translate="no">
      {showProject ? `${s.project}/${s.name}` : s.name}
    </Link>
  )
  if (services.length > NAMED) {
    const label = showProject
      ? t("incident.servicesIn", services.length, group.projects)
      : t("incident.services", services.length)
    return (
      <Members
        label={domains ? `${label}${t("common.sep")}${domains}` : label}
        items={services.map((s) => ({ key: s.id, node: link(s) }))}
      />
    )
  }
  return (
    <span className="type-meta text-muted-foreground">
      {t("home.affects")}
      {t("common.colon")}
      {services.map((s, i) => (
        <span key={s.id}>
          {i > 0 ? t("common.sep") : null}
          {link(s)}
        </span>
      ))}
      {domains ? `${t("common.sep")}${domains}` : null}
    </span>
  )
}

function Members({
  label,
  items,
}: {
  label: string
  items: { key: string; node: ReactNode; note?: ReactNode }[]
}) {
  return (
    <Collapsible>
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {label}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <ul className="mt-1 flex max-h-60 flex-col overflow-y-auto type-meta">
          {items.map((item) => (
            <li key={item.key} className="flex min-w-0 items-baseline gap-2 py-0.5">
              <span className="min-w-0 truncate">{item.node}</span>
              {item.note ? (
                <span className="shrink-0 text-muted-foreground">{item.note}</span>
              ) : null}
            </li>
          ))}
        </ul>
      </CollapsibleContent>
    </Collapsible>
  )
}
