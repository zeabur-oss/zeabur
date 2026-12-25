import { Link } from "@tanstack/react-router"

import type { Schemas } from "@/api/client"
import { FoldedRows, Section } from "@/components/section"
import { ServerState } from "@/components/server-state"
import { useT } from "@/i18n"
import { BAR_LIMITS, nodeFill } from "@/model/node-health"
import { healthRank } from "@/model/service"
import { NotMeasured, ServerLink, useFillText } from "@/routes/cluster/server-parts"
import { SegmentedBar } from "@zeabur-oss/design-system/components/segmented-bar"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

type NodeView = Schemas.NodeView

export const SERVERS_SHOWN = 5

/** Those with an issue first, worst first, then by name. */
const rankOf = (node: NodeView) => healthRank[node.issues[0]?.health ?? "ok"]
export const byRoom = (nodes: readonly NodeView[]) =>
  nodes.toSorted((a, b) => rankOf(a) - rankOf(b) || a.name.localeCompare(b.name))

/** Whether there is room: each server with its memory and disk, and whether a new replica fits. */
export function HomeServers({ nodes }: { nodes: readonly NodeView[] }) {
  const t = useT()
  if (nodes.length === 0) return null
  return (
    <Section
      id="home-servers"
      title={t("cluster.nodes")}
      action={
        <Link to="/cluster" className="type-body text-secondary hover:text-main hover:underline">
          {t("home.openCluster")}
        </Link>
      }
    >
      <div className="@container">
        <FoldedRows items={byRoom(nodes)} limit={SERVERS_SHOWN} keyOf={(node) => node.id}>
          {(node) => <ServerRow node={node} />}
        </FoldedRows>
      </div>
    </Section>
  )
}

function ServerRow({ node }: { node: NodeView }) {
  return (
    <div className="relative grid grid-cols-2 items-center gap-x-6 gap-y-2 px-5 py-3 type-body hover:bg-v2-surface-hover @3xl:grid-cols-home-server">
      <ServerLink name={node.name} />
      <ServerState node={node} className="justify-self-end @3xl:justify-self-start" />
      <Meter node={node} room="memory" />
      <Meter node={node} room="disk" />
    </div>
  )
}

/** A bar and its share; the amounts are in the tooltip. The bar opens the server, as its row does,
 * so a keyboard and a screen reader reach them too. */
function Meter({ node, room }: { node: NodeView; room: "memory" | "disk" }) {
  const t = useT()
  const text = useFillText()
  const fill = nodeFill(node, room)
  const label = t(`cluster.${room}`)
  const bar = (
    <SegmentedBar
      value={fill?.share ?? 0}
      segments={28}
      warning={BAR_LIMITS.warning}
      severe={BAR_LIMITS.severe}
    />
  )
  return (
    <div className="col-span-2 flex min-w-0 items-center gap-3 @3xl:col-span-1">
      <span className="w-14 shrink-0 text-secondary">{label}</span>
      {fill ? (
        <Tooltip content={text.amounts(room, fill)}>
          <Link
            to="/cluster/servers/$server"
            params={{ server: node.name }}
            aria-label={`${label}${t("common.colon")}${text.amounts(room, fill)}`}
            className="relative z-1 flex h-5 min-w-0 flex-1 items-center rounded"
          >
            {bar}
          </Link>
        </Tooltip>
      ) : (
        <span className="min-w-0 flex-1">{bar}</span>
      )}
      <span className="min-w-9 shrink-0 text-right whitespace-nowrap text-main tabular-nums">
        {fill ? text.share(fill) : <NotMeasured />}
      </span>
    </div>
  )
}
