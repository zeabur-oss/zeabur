import type { ReactNode } from "react"
import {
  TableBody,
  TableHeader,
  TableHead,
  Table,
  TableCell,
  TableRow,
} from "@zeabur-oss/design-system/components/table"
import { CardBody, Card } from "@zeabur-oss/design-system/components/card"
import { ServerState } from "@/components/server-state"

import type { Schemas } from "@/api/client"
import { useT } from "@/i18n"
import { podsOf } from "@/lib/amount"
import { cn } from "@/lib/utils"
import { nodeFill, systemName } from "@/model/node-health"
import {
  CopyAddress,
  fullTone,
  managesCluster,
  NotMeasured,
  ROOMS,
  ServerActions,
  ServerLink,
  ServerMeters,
  useFillText,
} from "@/routes/cluster/server-parts"

type NodeView = Schemas.NodeView

interface Shown {
  nodes: readonly NodeView[]
  skew: readonly Schemas.NodeSkew[]
}

export function ServerCards({ nodes, skew }: Shown) {
  const t = useT()
  return (
    <div className="@container">
      <ul
        aria-label={t("cluster.nodes")}
        className="grid grid-cols-1 gap-4 @xl:grid-cols-2 @4xl:grid-cols-3"
      >
        {nodes.map((node) => (
          <ServerCard key={node.id} node={node} skew={skew.find((s) => s.node === node.name)} />
        ))}
      </ul>
    </div>
  )
}

function ServerCard({ node, skew }: { node: NodeView; skew?: Schemas.NodeSkew }) {
  const t = useT()
  return (
    <li id={`node-${node.name}`} className="min-w-0 scroll-mt-20">
      <Card
        className="relative flex h-full flex-col"
        footer={
          <div className="flex w-full justify-between gap-3 type-meta text-secondary">
            <Replicas node={node} />
            <ServerNotes node={node} skew={skew} className="text-right" />
          </div>
        }
      >
        <CardBody className="flex-1">
          <div className="flex flex-col gap-4">
            <div>
              <div className="flex items-center justify-between gap-2">
                <ServerLink name={node.name} className="type-heading" />
                <ServerActions node={node} />
              </div>
              <ServerState node={node} />
            </div>
            <dl className="grid grid-cols-2 gap-x-4 type-meta">
              <CardFact label={t("node.address")}>
                {node.internalIp ? (
                  <span className="relative">
                    <CopyAddress address={node.internalIp} />
                  </span>
                ) : (
                  <NotMeasured />
                )}
              </CardFact>
              <CardFact label={t("node.system")}>
                <span className="truncate" translate="no">
                  {[systemName(node.osImage), node.architecture].join(t("common.sep"))}
                </span>
              </CardFact>
            </dl>
            <ServerMeters node={node} />
          </div>
        </CardBody>
      </Card>
    </li>
  )
}

function CardFact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex min-w-0 flex-col gap-0.5">
      <dt className="text-secondary">{label}</dt>
      <dd className="flex min-w-0 text-main">{children}</dd>
    </div>
  )
}

function Replicas({ node }: { node: NodeView }) {
  const t = useT()
  const placed = podsOf(node.requests)
  return (
    <span className="tabular-nums">
      {placed === undefined ? t("node.replicasNotRead") : t("clusterUsage.pods", placed)}
    </span>
  )
}

function ServerNotes({
  node,
  skew,
  className,
}: {
  node: NodeView
  skew?: Schemas.NodeSkew
  className?: string
}) {
  const t = useT()
  const notes = [
    managesCluster(node) ? t("node.managesCluster") : "",
    node.restricted ? t("node.restricted") : "",
  ].filter(Boolean)
  if (!notes.length && !skew) return null
  return (
    <span className={className}>
      {notes.join(t("common.sep"))}
      {skew ? (
        <span className={skew.unsupported ? "text-fail-strong" : "text-secondary"}>
          {notes.length ? t("common.sep") : null}
          {t("node.kubernetes", node.kubeletVersion)}
        </span>
      ) : null}
    </span>
  )
}

export function ServerList({ nodes, skew }: Shown) {
  const t = useT()
  return (
    <Card className="@container">
      <Table aria-label={t("cluster.nodes")} className="table-fixed @max-3xl:block">
        <TableHeader className="@max-3xl:hidden">
          <TableRow>
            <TableHead className="w-1/4">{t("cluster.sortName")}</TableHead>
            <TableHead>{t("node.state")}</TableHead>
            {ROOMS.map((room) => (
              <TableHead key={room}>{t(`cluster.${room}`)}</TableHead>
            ))}
            <TableHead className="w-24" />
          </TableRow>
        </TableHeader>
        <TableBody className="@max-3xl:block">
          {nodes.map((node) => (
            <ServerRow key={node.id} node={node} skew={skew.find((s) => s.node === node.name)} />
          ))}
        </TableBody>
      </Table>
    </Card>
  )
}

function ServerRow({ node, skew }: { node: NodeView; skew?: Schemas.NodeSkew }) {
  return (
    <TableRow
      id={`node-${node.name}`}
      className="relative scroll-mt-20 @max-3xl:grid @max-3xl:grid-cols-3"
    >
      <TableCell className="whitespace-normal @max-3xl:col-span-3">
        <div className="flex min-w-0 flex-col gap-0.5 @max-3xl:pr-20">
          <ServerLink name={node.name} />
          <span className="flex flex-wrap gap-x-2 type-meta text-secondary">
            <Replicas node={node} />
            <ServerNotes node={node} skew={skew} />
          </span>
        </div>
      </TableCell>
      <TableCell className="whitespace-normal @max-3xl:col-span-3">
        <ServerState node={node} />
      </TableCell>
      {ROOMS.map((room) => (
        <TableCell key={room} className="whitespace-normal">
          <Figure node={node} room={room} />
        </TableCell>
      ))}
      <TableCell className="@max-3xl:absolute @max-3xl:top-0 @max-3xl:right-0">
        <ServerActions node={node} compact />
      </TableCell>
    </TableRow>
  )
}

function Figure({ node, room }: { node: NodeView; room: (typeof ROOMS)[number] }) {
  const t = useT()
  const text = useFillText()
  const fill = nodeFill(node, room)
  return (
    <div className="flex min-w-0 flex-col type-meta tabular-nums">
      <span className="text-secondary @3xl:sr-only">{t(`cluster.${room}`)}</span>
      {fill ? (
        <>
          <span className={cn("text-sm", fullTone(room, fill) ?? "text-main")}>
            {text.share(fill)}
          </span>
          <span className="text-secondary">{text.amounts(room, fill)}</span>
        </>
      ) : (
        <NotMeasured />
      )}
    </div>
  )
}
