import { EmptyLine } from "@/components/empty-page"
import { listRowLinkVariants } from "@zeabur-oss/design-system/variants/list-row"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Section } from "@zeabur-oss/design-system/components/section"
import { Card } from "@zeabur-oss/design-system/components/card"
import { FoldedRows } from "@/components/folded"
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"

import { isUnread, shownData } from "@/api/client"
import { clusterUsageQuery, nodesQuery, projectQuery, usageQuery } from "@/api/queries"
import { Segmented } from "@/components/bits"
import { LoadingRows } from "@/components/page"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { useQuantityFormat } from "@/lib/quantity"
import {
  groups,
  lead,
  maximum,
  reserved,
  shownName,
  together,
  wholeOf,
  type ClusterUsage,
  type NamespaceUsage,
  type Resource,
} from "@/model/cluster-usage"
import { serviceId, type Service } from "@/model/service"
import { hasUsage, serviceUsage } from "@/model/usage"
import { Forbidden, NotListed } from "@/routes/cluster/forbidden"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { SegmentedBar } from "@zeabur-oss/design-system/components/segmented-bar"
import { podsOf } from "@/lib/amount"
import { providerState, resourceOf, unreadError } from "@/lib/status"

const ROWS_SHOWN = 8
const SERVICES_SHOWN = 5

interface Scale {
  resource: Resource
  measured: boolean
  /** What the shares are of, when the nodes were read. */
  size?: number
}

/** Amounts as the page writes them: measured CPU with two decimals, reserved CPU with one. */
function useAmount() {
  const t = useT()
  const f = useQuantityFormat()
  return (resource: Resource, value: number, measured: boolean) =>
    resource === "memory"
      ? f.memory(value)
      : measured
        ? f.cpu(value)
        : t("cluster.cores", f.cores(value))
}

export function UsageSection() {
  const t = useT()
  const usage = useQuery(clusterUsageQuery)
  const [resource, setResource] = useState<Resource>("memory")
  const data = usage.data
  return (
    <div id="cluster-usage" className="scroll-mt-6">
      <Section
        id="cluster-usage-title"
        title={t("clusterUsage.title")}
        count={data && data.items.length > 0 ? t("clusterUsage.share") : undefined}
        action={
          data && data.items.length > 0 ? (
            <Segmented
              label={t("clusterUsage.resource")}
              value={resource}
              onChange={setResource}
              options={[
                { value: "memory", label: t("cluster.memory") },
                { value: "cpu", label: t("cluster.cpu") },
              ]}
            />
          ) : null
        }
      >
        {usage.isPending ? (
          <LoadingRows label={t("common.loading")} rows={2} />
        ) : isUnread(usage) ? (
          <NotListed error={usage.error} what={t("clusterUsage.whatPods")} resource="pods" />
        ) : (
          <Usage data={usage.data} resource={resource} />
        )}
      </Section>
    </div>
  )
}

function Usage({ data, resource }: { data: ClusterUsage; resource: Resource }) {
  const t = useT()
  const nodes = useQuery(nodesQuery).data
  if (data.items.length === 0)
    return <p className="text-secondary">{t("clusterUsage.nothingRunning")}</p>
  const measured = !data.usageError
  const parts = groups(data.items, resource)
  const { size, system, free } = wholeOf(parts, resource, measured, nodes)
  const scale = { resource, measured, size }
  const known = data.items.some((i) => i.adopted !== undefined)
  return (
    <div className="@container flex flex-col gap-3">
      <Card>
        {parts.projects.length > 0 ? (
          <FoldedRows items={parts.projects} limit={ROWS_SHOWN} keyOf={(item) => item.namespace}>
            {(item) => (
              <li>
                <ProjectRow item={item} scale={scale} />
              </li>
            )}
          </FoldedRows>
        ) : null}
        {parts.others.length > 0 ? (
          <NamespacesRow
            name={known ? t("clusterUsage.others") : t("clusterUsage.namespaces")}
            amount={together(parts.others, resource)}
            items={parts.others}
            scale={scale}
          />
        ) : null}
        {system > 0 ? (
          <NamespacesRow
            name={t("clusterUsage.system")}
            amount={system}
            items={parts.system}
            scale={scale}
          />
        ) : null}
        {free === undefined ? null : (
          <Row
            name={measured ? t("clusterUsage.free") : t("clusterUsage.notReserved")}
            amount={free}
            scale={scale}
            quiet
          />
        )}
      </Card>
      <Notes data={data} />
    </div>
  )
}

function Notes({ data }: { data: ClusterUsage }) {
  const t = useT()
  const lines: string[] = []
  const usage = providerState(data.usageError)
  if (usage !== "installed") lines.push(t(`clusterUsage.unknown.${usage}`))
  if (data.podScan === "partial") lines.push(t("cluster.partialPods", data.podsScanned))
  const metricsRefused = usage === "refused"
  const namespacesRefused = data.errors.some((e) => resourceOf(e) === "namespaces")
  return (
    <>
      {lines.length > 0 ? (
        <ul className="flex flex-col gap-1 type-meta text-secondary">
          {lines.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      ) : null}
      {metricsRefused || namespacesRefused ? (
        <Forbidden
          what={metricsRefused ? t("clusterUsage.whatUsage") : t("clusterUsage.whatProjects")}
          missing={[
            ...(metricsRefused
              ? [{ group: "metrics.k8s.io", resources: ["pods"], verbs: ["list"] }]
              : []),
            ...(namespacesRefused
              ? [{ group: "", resources: ["namespaces"], verbs: ["list"] }]
              : []),
          ]}
          role="overview"
        />
      ) : null}
    </>
  )
}

/** One part of the cluster: its bar is its share of the whole. */
function Row({
  name,
  note,
  amount,
  details,
  scale,
  quiet = false,
  trigger,
}: {
  name: ReactNode
  note?: string
  amount: number
  /** What it reserves and may use at most, on the bar. */
  details?: string
  scale: Scale
  /** Room that is left has no bar. */
  quiet?: boolean
  trigger?: ReactNode
}) {
  const say = useAmount()
  const format = useQuantityFormat()
  const share = scale.size ? amount / scale.size : undefined
  const bar =
    share === undefined || quiet ? null : (
      <SegmentedBar value={share} warning={2} severe={2} label={details} />
    )
  return (
    <div className="grid grid-cols-usage-phone items-center gap-x-3 gap-y-2 px-3 py-2.5 sm:px-4 @2xl:grid-cols-usage">
      <div className="flex min-w-0 flex-col">
        {name}
        {note ? <span className="type-meta text-secondary">{note}</span> : null}
      </div>
      <div className="@max-2xl:order-last @max-2xl:col-span-full @max-2xl:empty:hidden">
        {bar && details ? (
          <Tooltip content={details}>
            <div className="py-1">{bar}</div>
          </Tooltip>
        ) : bar ? (
          <div className="py-1">{bar}</div>
        ) : null}
      </div>
      <span className="text-right text-sm text-main tabular-nums">
        {say(scale.resource, amount, scale.measured)}
      </span>
      <span className="text-right type-meta text-secondary tabular-nums">
        {share === undefined ? null : format.share(share)}
      </span>
      <span className="-my-1.5 flex justify-end">{trigger}</span>
    </div>
  )
}

/** Opens what a row is made of; named after the row. */
function More({ label }: { label: string }) {
  return (
    <CollapsibleTrigger variant="disclosure">
      <span className="sr-only">{label}</span>
    </CollapsibleTrigger>
  )
}

function ProjectRow({ item, scale }: { item: NamespaceUsage; scale: Scale }) {
  const t = useT()
  return (
    <Collapsible>
      <Row
        name={
          <Link
            to="/projects/$project"
            params={{ project: item.namespace }}
            className="min-w-0 self-start truncate text-sm font-medium text-main hover:underline"
            translate="no"
          >
            {shownName(item)}
          </Link>
        }
        note={useReplicas()(item)}
        amount={lead(item, scale.resource)}
        details={useDetails()(item, scale)}
        scale={scale}
        trigger={<More label={t("clusterUsage.servicesOf", shownName(item))} />}
      />
      <CollapsibleContent>
        <Services project={item.namespace} resource={scale.resource} />
      </CollapsibleContent>
    </Collapsible>
  )
}

/** Namespaces that are no project, as one row that opens to each. */
function NamespacesRow({
  name,
  amount,
  items,
  scale,
}: {
  name: string
  amount: number
  items: readonly NamespaceUsage[]
  scale: Scale
}) {
  const t = useT()
  const say = useAmount()
  const replicas = useReplicas()
  return (
    <Collapsible>
      <Row
        name={<span className="text-sm text-main">{name}</span>}
        amount={amount}
        scale={scale}
        trigger={
          items.length > 0 ? <More label={t("clusterUsage.namespacesOf", name)} /> : undefined
        }
      />
      <CollapsibleContent>
        <ul aria-label={name} className="divide-y divide-rule bg-plane">
          {items.map((item) => (
            <ListRow
              key={item.namespace}
              title={
                <span className="min-w-0 truncate font-medium" translate="no">
                  {item.namespace}
                </span>
              }
              description={replicas(item)}
              meta={
                <span className="tabular-nums">
                  {say(scale.resource, lead(item, scale.resource), scale.measured)}
                </span>
              }
            />
          ))}
        </ul>
      </CollapsibleContent>
    </Collapsible>
  )
}

function useReplicas() {
  const t = useT()
  return (item: NamespaceUsage) => {
    const unmeasured = item.usage ? item.pods - (podsOf(item.usage) ?? 0) : 0
    return [
      t("clusterUsage.pods", item.pods),
      unmeasured > 0 ? t("clusterUsage.notMeasured", unmeasured) : "",
    ]
      .filter(Boolean)
      .join(t("common.sep"))
  }
}

/** What a project reserves, and the most it may use, of the chosen resource. */
function useDetails() {
  const t = useT()
  const amount = useAmount()
  return (item: NamespaceUsage, { resource, measured }: Scale) => {
    const asked = reserved(item, resource)
    const most = maximum(item, resource)
    const details = [
      measured && asked > 0 ? t("clusterUsage.reserved", amount(resource, asked, false)) : "",
      most ? t("cluster.limits", amount(resource, most, false)) : "",
    ].filter(Boolean)
    return details.length > 0 ? details.join(t("common.sep")) : undefined
  }
}

function UsedRow({
  project,
  service,
  used,
  measured,
}: {
  project: string
  service: Service
  used: ReturnType<typeof serviceUsage>
  measured: boolean
}) {
  const t = useT()
  const amount = useAmount()
  return (
    <ListRow
      title={
        <Link
          {...serviceLink(project, service)}
          data-slot="row-link"
          className={listRowLinkVariants()}
          translate="no"
        >
          {service.name}
        </Link>
      }
      meta={
        <div className="flex flex-wrap gap-4">
          {used?.outOfMemory ? (
            <span className="flex items-center gap-1.5 text-fail-strong">
              <StatusDot health="fail" />
              {t("usage.note.oom")}
            </span>
          ) : null}
          {used ? (
            <span className="flex gap-4 tabular-nums">
              <span className="w-20 text-right">{amount("cpu", used.cpu ?? 0, true)}</span>
              <span className="w-20 text-right">{amount("memory", used.memory ?? 0, true)}</span>
            </span>
          ) : measured ? (
            <span className="text-secondary">{t("usage.noSampleShort")}</span>
          ) : null}
        </div>
      }
    />
  )
}

/** The services with what each uses now, the largest amount of `resource` first. */
const usedMost = (
  services: readonly Service[],
  metrics: Parameters<typeof serviceUsage>[1],
  resource: Resource,
) =>
  services
    .filter(hasUsage)
    .map((service) => ({ service, used: serviceUsage(service, metrics) }))
    .toSorted(
      (a, b) =>
        (b.used?.[resource] ?? -1) - (a.used?.[resource] ?? -1) ||
        a.service.name.localeCompare(b.service.name),
    )

function UsedList({
  project,
  rows,
  state,
}: {
  project: string
  rows: ReturnType<typeof usedMost>
  state: ReturnType<typeof providerState> | "failed"
}) {
  const t = useT()
  const [all, setAll] = useState(false)
  const shown = all ? rows : rows.slice(0, SERVICES_SHOWN)
  return (
    <div className="mt-3 flex flex-col gap-1">
      {state !== "installed" ? (
        <p className="type-meta text-secondary">{t(`usage.why.${state}`)}</p>
      ) : null}
      <ul aria-label={t("project.services")} className="divide-y divide-rule bg-plane">
        {shown.map(({ service, used }) => (
          <UsedRow
            key={serviceId(service)}
            project={project}
            service={service}
            used={used}
            measured={state === "installed"}
          />
        ))}
      </ul>
      {rows.length > SERVICES_SHOWN ? (
        <Collapsible open={all} onOpenChange={setAll}>
          <CollapsibleTrigger variant="row">
            {all ? t("cluster.fewer") : t("cluster.more", rows.length - SERVICES_SHOWN)}
          </CollapsibleTrigger>
        </Collapsible>
      ) : null}
    </div>
  )
}

/** A project's services with what each uses now, from the project's own usage read. */
function Services({ project, resource }: { project: string; resource: Resource }) {
  const t = useT()
  const read = useQuery(projectQuery(project))
  const usage = useQuery(usageQuery(project))
  if (read.isPending || usage.isPending)
    return (
      <div className="pt-3">
        <LoadingRows label={t("common.loading")} rows={2} />
      </div>
    )
  if (isUnread(read)) return <EmptyLine>{t("clusterUsage.servicesUnreadable")}</EmptyLine>
  const metrics = shownData(usage)
  const state = isUnread(usage) ? "failed" : providerState(unreadError(metrics?.pods))
  const rows = usedMost(read.data.services, metrics, resource)
  if (rows.length === 0) return <EmptyLine>{t("clusterUsage.noServices")}</EmptyLine>
  return <UsedList project={project} rows={rows} state={state} />
}
