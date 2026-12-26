import { EmptyLine } from "@/components/empty-page"
// The services that run on one server, those of the projects first.
import {
  CollapsibleTrigger,
  CollapsibleContent,
  Collapsible,
} from "@zeabur-oss/design-system/components/collapsible"
import {
  TableBody,
  TableCell,
  TableRow,
  TableHeader,
  TableHead,
  Table,
} from "@zeabur-oss/design-system/components/table"
import { listRowLinkVariants } from "@zeabur-oss/design-system/variants/list-row"
import { Section } from "@zeabur-oss/design-system/components/section"
import { Card } from "@zeabur-oss/design-system/components/card"

import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState } from "react"

import { isUnread, type Schemas } from "@/api/client"
import { nodeServicesQuery } from "@/api/node-services"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { UnreadKinds } from "@/components/refused"
import { useT } from "@/i18n"
import type { Translate } from "@/i18n"
import { memoryOf } from "@/lib/amount"
import { serviceLink } from "@/lib/place"
import { useQuantityFormat } from "@/lib/quantity"
import { resourceOf, unusable } from "@/lib/status"

import { NotMeasured } from "@/routes/cluster/server-parts"

type NodeService = Schemas.NodeService

const ROWS_SHOWN = 12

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
    <div id="server-services" className="scroll-mt-6">
      <Section
        id="server-services-title"
        title={t(stopped ? "server.placed" : "server.services")}
        note={!unknown && read.data ? scanNote(t, read.data.podScan) : undefined}
      >
        {read.isPending ? (
          <LoadingRows label={t("common.loading")} rows={3} />
        ) : isUnread(read) ? (
          <Problem error={read.error} />
        ) : (
          <Services data={read.data} unknown={unknown} />
        )}
      </Section>
    </div>
  )
}

/** Those of the projects and the others. All are visible when it is unknown which is which. */
const splitOf = (items: NodeService[], unknown: boolean) =>
  unknown
    ? [items, []]
    : [items.filter((item) => item.project), items.filter((item) => !item.project)]

function Columns({ unknown }: { unknown: boolean }) {
  const t = useT()
  return (
    <TableHeader className="@max-lg:hidden">
      <TableRow>
        <TableHead>{t("projectChanges.service")}</TableHead>
        <TableHead>{t(unknown ? "clusterUsage.namespaces" : "projects.adopted")}</TableHead>
        <TableHead>{t("cluster.pods")}</TableHead>
        <TableHead className="text-right">{t("resources.memory")}</TableHead>
      </TableRow>
    </TableHeader>
  )
}

function Services({ data, unknown }: { data: Schemas.NodeServices; unknown: boolean }) {
  const t = useT()
  const [all, setAll] = useState(false)
  if (unknown && !data.items.length) return <UnreadKinds errors={data.errors} />
  const [visible, others] = splitOf(data.items, unknown)
  return (
    <div className="@container flex flex-col gap-3">
      <Card>
        {visible.length > 0 ? (
          <Collapsible open={all} onOpenChange={setAll}>
            <div className="divide-y divide-rule">
              <Table className="table-fixed @max-lg:block">
                <Columns unknown={unknown} />
                <TableBody className="@max-lg:block">
                  {(all ? visible : visible.slice(0, ROWS_SHOWN)).map((item) => (
                    <ServiceRow key={keyOf(item)} item={item} />
                  ))}
                </TableBody>
              </Table>
              {visible.length > ROWS_SHOWN ? (
                <CollapsibleTrigger variant="row">
                  {all ? t("services.showFewer") : t("common.more", visible.length - ROWS_SHOWN)}
                </CollapsibleTrigger>
              ) : null}
            </div>
          </Collapsible>
        ) : (
          <EmptyLine>
            {t(unusable(data.errors).length > 0 ? "projects.partlyRead" : "server.services.none")}
          </EmptyLine>
        )}
        <OtherServices items={others} />
      </Card>
      <UnreadKinds errors={data.errors} />
    </div>
  )
}

/** What the cluster itself needs, closed until someone asks. */
function OtherServices({ items }: { items: NodeService[] }) {
  const t = useT()
  if (!items.length) return null
  return (
    <Collapsible>
      <CollapsibleTrigger variant="row">
        {t("server.services.others", items.length)}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <Table
          aria-label={t("server.services.others", items.length)}
          className="table-fixed @max-lg:block"
        >
          <TableBody className="@max-lg:block">
            {items.map((item) => (
              <ServiceRow key={keyOf(item)} item={item} />
            ))}
          </TableBody>
        </Table>
      </CollapsibleContent>
    </Collapsible>
  )
}
function ServiceRow({ item }: { item: NodeService }) {
  const t = useT()
  const { memory } = useQuantityFormat()
  const { workload, service, project, replicas, total } = item
  const used = item.usage ? memoryOf(item.usage) : undefined
  const amount = used === undefined ? <NotMeasured /> : memory(used)
  return (
    <TableRow className="relative @max-lg:flex">
      <TableCell className="min-w-0 @max-lg:flex-1">
        <div className="truncate">
          {project && service ? (
            <Link
              {...serviceLink(workload.namespace, service)}
              data-slot="row-link"
              className={listRowLinkVariants({ className: "font-medium" })}
              translate="no"
            >
              {workload.name}
            </Link>
          ) : (
            <span className="truncate font-medium text-main" translate="no">
              {workload.name}
            </span>
          )}
        </div>
        <div className="mt-0.5 truncate text-secondary @lg:hidden" translate="no">
          {workload.namespace}
        </div>
      </TableCell>
      <TableCell className="min-w-0 @max-lg:hidden" translate="no">
        <div className="truncate text-secondary">{workload.namespace}</div>
      </TableCell>
      <TableCell className="@max-lg:text-right">
        <div className="mb-0.5 tabular-nums @lg:hidden">{amount}</div>
        <span aria-hidden="true" className="tabular-nums @max-lg:text-secondary">
          <span className="@lg:hidden">{t("cluster.pods")} </span>
          {replicas === total ? replicas : t("server.replicasOf", replicas, total)}
        </span>
        <span className="sr-only">{t("server.replicasHere", replicas, total)}</span>
      </TableCell>
      <TableCell className="text-right @max-lg:hidden">
        <span className="tabular-nums">{amount}</span>
      </TableCell>
    </TableRow>
  )
}
