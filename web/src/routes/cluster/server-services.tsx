import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState } from "react"
import CubeIcon from "~icons/ph/cube"
import CpuIcon from "~icons/ph/cpu"
import GearSixIcon from "~icons/ph/gear-six"
import { isUnread, type Schemas } from "@/api/client"
import { nodeServicesQuery } from "@/api/node-services"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { UnreadKinds } from "@/components/refused"
import { SortHeading } from "@/components/sort-heading"
import { ServiceMenus, ServiceMenuButton, useServiceMenu } from "@/components/service-menu"
import { useServiceSelection } from "@/components/service-selection"
import { useT, type Translate } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { useQuantityFormat } from "@/lib/quantity"
import { providerState, resourceOf } from "@/lib/status"
import { cn } from "@/lib/utils"
import { serverRows, sortedRows, type ServerColumn, type ServerRow } from "@/model/node-services"
import { Forbidden } from "@/routes/cluster/forbidden"
import { Section } from "@/routes/cluster/section"
import { NotMeasured } from "@/routes/cluster/server-parts"

function scanNote(t: Translate, scan: Schemas.NodeServices["podScan"]) {
  if (scan === "unreadable") return t("server.services.ownProjects")
  if (scan === "partial") return t("server.services.partial")
}

export function RunningServices({ node, stopped }: { node: Schemas.NodeView; stopped: boolean }) {
  const t = useT()
  const read = useQuery(nodeServicesQuery(node.name))
  const unknown = read.data?.errors.some((e) => resourceOf(e) === "namespaces") ?? false
  return (
    <Section
      id="server-services"
      title={t(stopped ? "server.placed" : "server.services")}
      description={!unknown && read.data ? scanNote(t, read.data.podScan) : undefined}
    >
      {read.isPending ? (
        <LoadingRows label={t("common.loading")} rows={3} />
      ) : isUnread(read) ? (
        <Problem error={read.error} />
      ) : (
        <>
          {unknown && !read.data.items.length ? null : (
            <Services rows={serverRows(t, read.data)} node={node.name} unknown={unknown} />
          )}
          <UsageNote error={read.data.usageError} />
          <UnreadKinds errors={read.data.errors} />
        </>
      )}
    </Section>
  )
}

function UsageNote({ error }: { error: Schemas.NodeServices["usageError"] }) {
  const t = useT()
  const state = providerState(error)
  if (state === "installed") return null
  if (state === "refused")
    return (
      <Forbidden
        what={t("clusterUsage.whatUsage")}
        missing={[{ group: "metrics.k8s.io", resources: ["pods"], verbs: ["list"] }]}
        role="overview"
      />
    )
  return <p>{t(state === "not-installed" ? "cluster.noMetrics" : "cluster.metricsUnavailable")}</p>
}

function Services({
  rows,
  node,
  unknown,
}: {
  rows: ServerRow[]
  node: string
  /** Whether a namespace is a project could not be read. */
  unknown: boolean
}) {
  const services = rows.flatMap((r) => r.item?.actions ?? [])
  return (
    <ServiceMenus node={node} services={services}>
      <Table rows={rows} unknown={unknown} />
    </ServiceMenus>
  )
}

function Table({ rows, unknown }: { rows: ServerRow[]; unknown: boolean }) {
  const t = useT()
  const [{ column, descending }, sort] = useState<{ column: ServerColumn; descending: boolean }>({
    column: "memory",
    descending: true,
  })
  const list = sortedRows(rows, column, descending)
  const services = list.flatMap((r) => r.item?.actions ?? [])
  const selection = useServiceSelection(services, services)
  const head = (by: ServerColumn, label: string, className: string) => (
    <SortHeading
      active={column === by}
      descending={descending}
      label={label}
      className={className}
      onSort={() => sort({ column: by, descending: column === by ? !descending : by !== "name" })}
    />
  )
  return (
    <div className="flex flex-col gap-3" onKeyDown={selection.keys}>
      <div className="max-h-frame overflow-auto rounded-xl border bg-card">
        <table aria-label={t("server.services")} className="w-full table-fixed text-sm">
          <thead className="sticky top-0 z-10 bg-card">
            <tr>
              {head("name", t("projectChanges.service"), "pl-3 sm:pl-5")}
              <th className="w-1/5 px-3 text-left type-meta font-medium text-muted-foreground shadow-rule max-lg:hidden">
                {t(unknown ? "clusterUsage.namespaces" : "projects.adopted")}
              </th>
              {head("replicas", t("cluster.pods"), "w-24 text-right max-sm:hidden")}
              {head("cpu", t("resources.cpu"), "w-16 px-1 text-right sm:w-28 sm:px-3")}
              {head("memory", t("resources.memory"), "w-24 px-1 text-right sm:w-32 sm:px-3")}
              <th className="w-10 shadow-rule sm:w-12" aria-label={t("service.more")} />
            </tr>
          </thead>
          <tbody className="divide-y">
            {list.map((row) => (
              <Line key={row.key} row={row} selection={selection} />
            ))}
          </tbody>
        </table>
      </div>
      {selection.bar}
    </div>
  )
}

function Line({
  row,
  selection,
}: {
  row: ServerRow
  selection: ReturnType<typeof useServiceSelection>
}) {
  const { item, name } = row
  const project = item?.workload.namespace
  const service = item?.actions
  if (!service)
    return (
      <tr>
        <td className="py-3 pr-1 pl-3 sm:pl-5">
          <div className="flex items-center gap-2 font-medium">
            <OtherIcon row={row} />
            {row.key === "components" ? (
              <Link to="/cluster/components" className="hover:underline">
                {name}
              </Link>
            ) : (
              <div className="min-w-0" translate={item ? "no" : undefined}>
                <span className="block truncate">{name}</span>
                {project ? <ProjectBelow name={project} /> : null}
              </div>
            )}
          </div>
        </td>
        <td className="px-3 text-secondary max-lg:hidden">{project ?? "—"}</td>
        <Values row={row} />
        <td />
      </tr>
    )
  return <ServiceLine row={row} service={service} selected={selection.row(service)} />
}

function ServiceLine({
  row,
  service,
  selected,
}: {
  row: ServerRow
  service: Schemas.NodeServiceActions
  selected: ReturnType<ReturnType<typeof useServiceSelection>["row"]>
}) {
  const menu = useServiceMenu(selected.target)
  const { namespace: project } = service
  const { name } = selected
  return (
    <tr
      {...menu.handlers}
      aria-selected={selected.checked}
      className={cn(
        "group/row relative",
        selected.checked ? "bg-(--brand-soft)" : "hover:bg-hover",
      )}
    >
      <td className="py-3 pr-1 pl-3 sm:pl-5">
        <div className="flex items-center gap-2">
          {selected.icon}
          <div className="min-w-0 font-medium">
            <Link
              {...serviceLink(project, service)}
              translate="no"
              title={name}
              onClick={selected.click}
              className="block truncate after:absolute after:inset-0 hover:underline"
            >
              {name}
            </Link>
            <ProjectBelow name={project} />
          </div>
        </div>
      </td>
      <td className="truncate px-3 text-secondary max-lg:hidden" translate="no">
        {project}
      </td>
      <Values row={row} />
      <td className="pr-1 sm:pr-2">
        <ServiceMenuButton name={selected.control} onClick={menu.button} />
      </td>
    </tr>
  )
}

function ProjectBelow({ name }: { name: string }) {
  return (
    <span translate="no" className="block truncate type-meta font-normal text-secondary lg:hidden">
      {name}
    </span>
  )
}

function OtherIcon({ row }: { row: ServerRow }) {
  const Icon = row.item ? GearSixIcon : row.key === "components" ? CubeIcon : CpuIcon
  return (
    <span className="grid size-5 shrink-0 place-items-center text-secondary">
      <Icon aria-hidden="true" className="size-3.5" />
    </span>
  )
}

function Values({ row: { item, cpu, memory } }: { row: ServerRow }) {
  const t = useT()
  const format = useQuantityFormat()
  return (
    <>
      <td className="px-3 text-right tabular-nums max-sm:hidden">
        {item ? (
          <>
            <span aria-hidden="true">
              {item.replicas === item.total
                ? item.replicas
                : t("server.replicasOf", item.replicas, item.total)}
            </span>
            <span className="sr-only">{t("server.replicasHere", item.replicas, item.total)}</span>
          </>
        ) : (
          "—"
        )}
      </td>
      <td className="px-1 text-right tabular-nums sm:px-3">
        {cpu === undefined ? (
          <NotMeasured />
        ) : (
          <>
            <span className="sm:hidden">{format.coresExact(cpu)}</span>
            <span className="max-sm:hidden">{format.cpu(cpu)}</span>
          </>
        )}
      </td>
      <td className="px-1 text-right tabular-nums sm:px-3">
        {memory === undefined ? <NotMeasured /> : format.memory(memory)}
        {item?.nearLimit ? (
          <span className="block type-meta text-warn-strong">{t("server.services.close")}</span>
        ) : null}
      </td>
    </>
  )
}
