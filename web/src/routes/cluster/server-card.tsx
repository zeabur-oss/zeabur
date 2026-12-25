import { ServerState } from "@/components/server-state"
import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { NodeShellPods } from "@/components/node-shell"
import { ColumnNames, Sheet } from "@/components/section"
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
    <li
      id={`node-${node.name}`}
      className="relative flex min-w-0 scroll-mt-20 flex-col rounded-xl border border-v2-border bg-card transition-colors hover:bg-table-row-hover"
    >
      <div className="flex flex-1 flex-col gap-4 px-5 py-4">
        <div>
          <div className="flex min-h-7 items-center justify-between gap-2">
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
        <div className="relative empty:hidden">
          <NodeShellPods node={node.name} />
        </div>
      </div>
      <div className="flex justify-between gap-3 border-t border-v2-border px-5 py-3 type-meta text-secondary">
        <Replicas node={node} />
        <ServerNotes node={node} skew={skew} className="text-right" />
      </div>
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

/** What sets the server apart from the others, if anything does. */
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
  if (notes.length === 0 && !skew) return null
  return (
    <span className={className}>
      {notes.join(t("common.sep"))}
      {skew ? (
        <span className={skew.unsupported ? "text-fail-strong" : "text-warn-strong"}>
          {notes.length > 0 ? t("common.sep") : null}
          {t("node.kubernetes", node.kubeletVersion)}
        </span>
      ) : null}
    </span>
  )
}

const COLUMNS = "@3xl:grid-cols-server-list"

/** The same servers as rows, to compare many of them. */
export function ServerList({ nodes, skew }: Shown) {
  const t = useT()
  return (
    <div className="@container">
      <Sheet>
        <ColumnNames className={cn("hidden @3xl:grid", COLUMNS)}>
          <span>{t("cluster.sortName")}</span>
          <span>{t("node.state")}</span>
          {ROOMS.map((room) => (
            <span key={room}>{t(`cluster.${room}`)}</span>
          ))}
          <span />
        </ColumnNames>
        <ul aria-label={t("cluster.nodes")} className="divide-y divide-v2-border">
          {nodes.map((node) => (
            <ServerRow key={node.id} node={node} skew={skew.find((s) => s.node === node.name)} />
          ))}
        </ul>
      </Sheet>
    </div>
  )
}

function ServerRow({ node, skew }: { node: NodeView; skew?: Schemas.NodeSkew }) {
  return (
    <li
      id={`node-${node.name}`}
      className="relative scroll-mt-20 px-5 py-3.5 transition-colors hover:bg-table-row-hover"
    >
      <div className={cn("grid grid-cols-3 items-center gap-x-6 gap-y-3", COLUMNS)}>
        <div className="flex min-w-0 flex-col gap-0.5 pr-20 @max-3xl:col-span-3 @3xl:pr-0">
          <ServerLink name={node.name} className="text-sm" />
          <span className="flex flex-wrap gap-x-2 type-meta text-secondary">
            <Replicas node={node} />
            <ServerNotes node={node} skew={skew} />
          </span>
        </div>
        <ServerState node={node} className="col-span-3 @3xl:col-span-1" />
        {ROOMS.map((room) => (
          <Figure key={room} node={node} room={room} />
        ))}
        <div className="absolute top-3 right-3 @3xl:static @3xl:-mr-2 @3xl:justify-self-end">
          <ServerActions node={node} compact />
        </div>
      </div>
      <div className="relative mt-2 empty:hidden">
        <NodeShellPods node={node.name} />
      </div>
    </li>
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
          <span className={cn("text-sm", fullTone(node, room, fill) ?? "text-main")}>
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
