// The services that run on one server, those of the projects first.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState } from "react"
import CaretDownIcon from "~icons/ph/caret-down"

import { isUnread, type Schemas } from "@/api/client"
import { nodeServicesQuery } from "@/api/node-services"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { UnreadKinds } from "@/components/refused"
import { ColumnNames, FoldedRows, Sheet } from "@/components/section"
import { useT } from "@/i18n"
import type { Translate } from "@/i18n"
import { memoryOf } from "@/lib/amount"
import { serviceLink } from "@/lib/place"
import { useQuantityFormat } from "@/lib/quantity"
import { resourceOf, unusable } from "@/lib/status"
import { cn } from "@/lib/utils"
import { Section } from "@/routes/cluster/section"
import { NotMeasured } from "@/routes/cluster/server-parts"

type NodeService = Schemas.NodeService

const ROWS_SHOWN = 12
const COLUMNS = "@lg:grid-cols-server-services"

const keyOf = ({ workload: w }: NodeService) => `${w.namespace}/${w.kind}/${w.name}`

function scanNote(t: Translate, scan: Schemas.NodeServices["podScan"]) {
  if (scan === "unreadable") return t("server.services.ownProjects")
  if (scan === "partial") return t("server.services.partial")
}

export function RunningServices({ server, stopped }: { server: string; stopped: boolean }) {
  const t = useT()
  const read = useQuery(nodeServicesQuery(server))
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
        <Services data={read.data} unknown={unknown} />
      )}
    </Section>
  )
}

function Services({ data, unknown }: { data: Schemas.NodeServices; unknown: boolean }) {
  const t = useT()
  if (unknown && !data.items.length) return <UnreadKinds errors={data.errors} />
  const visible = unknown ? data.items : data.items.filter((item) => item.project)
  const others = unknown ? [] : data.items.filter((item) => !item.project)
  return (
    <div className="@container flex flex-col gap-3">
      <Sheet>
        {visible.length > 0 ? (
          <>
            <ColumnNames className={cn("hidden @lg:grid", COLUMNS)}>
              <span>{t("projectChanges.service")}</span>
              <span>{t(unknown ? "clusterUsage.namespaces" : "projects.adopted")}</span>
              <span>{t("cluster.pods")}</span>
              <span className="text-right">{t("resources.memory")}</span>
            </ColumnNames>
            <FoldedRows items={visible} limit={ROWS_SHOWN} keyOf={keyOf}>
              {(item) => <ServiceRow item={item} />}
            </FoldedRows>
          </>
        ) : (
          <p className="px-5 py-4 type-body text-secondary">
            {t(unusable(data.errors).length > 0 ? "projects.partlyRead" : "server.services.none")}
          </p>
        )}
        <OtherServices items={others} />
      </Sheet>
      <UnreadKinds errors={data.errors} />
    </div>
  )
}

/** What the cluster itself needs, closed until someone asks. */
function OtherServices({ items }: { items: NodeService[] }) {
  const t = useT()
  const [open, setOpen] = useState(false)
  if (items.length === 0) return null
  return (
    <>
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="flex h-11 w-full items-center gap-2 px-5 focus-inset type-body text-secondary hover:bg-v2-surface-hover hover:text-main"
      >
        <CaretDownIcon className={cn("size-3.5", open && "rotate-180")} aria-hidden="true" />
        {t("server.services.others", items.length)}
      </button>
      {open ? (
        <ul className="divide-y divide-v2-border">
          {items.map((item) => (
            <li key={keyOf(item)}>
              <ServiceRow item={item} />
            </li>
          ))}
        </ul>
      ) : null}
    </>
  )
}

function ServiceRow({ item }: { item: NodeService }) {
  const t = useT()
  const { memory } = useQuantityFormat()
  const { workload, service, project, replicas, total } = item
  const used = item.usage ? memoryOf(item.usage) : undefined
  return (
    <div
      className={cn(
        "relative grid grid-cols-server-services-narrow items-center gap-x-6 px-5 py-3 type-body transition-colors hover:bg-table-row-hover",
        COLUMNS,
      )}
    >
      {project && service ? (
        <Link
          {...serviceLink(workload.namespace, service)}
          className="truncate font-medium text-main outline-none after:absolute after:inset-0 focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-ring"
          translate="no"
        >
          {workload.name}
        </Link>
      ) : (
        <span className="truncate font-medium text-main" translate="no">
          {workload.name}
        </span>
      )}
      <span className="truncate text-secondary @max-lg:row-start-2" translate="no">
        {workload.namespace}
      </span>
      <span className="text-main tabular-nums @max-lg:col-start-2 @max-lg:row-start-2 @max-lg:text-right @max-lg:text-secondary">
        <span aria-hidden="true">
          <span className="@lg:hidden">{t("cluster.pods")} </span>
          {replicas === total ? replicas : t("server.replicasOf", replicas, total)}
        </span>
        <span className="sr-only">{t("server.replicasHere", replicas, total)}</span>
      </span>
      <span className="text-right text-main tabular-nums @max-lg:col-start-2 @max-lg:row-start-1">
        {used === undefined ? <NotMeasured /> : memory(used)}
      </span>
    </div>
  )
}
