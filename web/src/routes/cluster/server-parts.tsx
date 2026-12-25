// What a server's card, its row in the list and its page have in common.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { nodeManifestQuery } from "@/api/node-manifest"
import { Frame } from "@/components/members/frame"
import { NodeShells } from "@/components/node-shell"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { YamlBlock } from "@/components/yaml"
import { useT } from "@/i18n"
import { useCopied } from "@/lib/copy"
import { useQuantityFormat } from "@/lib/quantity"
import { cn } from "@/lib/utils"
import { fillShows, nodeFill, type Fill } from "@/model/node-health"
import {
  MaintainButton,
  NodeDialog,
  NodeMenu,
  type NodeOpen,
} from "@/routes/cluster/node-maintenance"
import { Button } from "@zeabur-oss/design-system/components/button"
import { SegmentedBar } from "@zeabur-oss/design-system/components/segmented-bar"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

type NodeView = Schemas.NodeView

export const managesCluster = (node: NodeView) => node.roles.includes("control-plane")

/** The name; its link covers the whole card or row. */
export function ServerLink({ name, className }: { name: string; className?: string }) {
  return (
    <Link
      to="/cluster/servers/$server"
      params={{ server: name }}
      className={cn(
        "min-w-0 truncate font-medium text-main outline-none after:absolute after:inset-0 after:rounded-xl focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-ring",
        className,
      )}
      translate="no"
    >
      {name}
    </Link>
  )
}

/** The terminal and the menu, over the link that covers the card or row. The server's own page
 * also has the main action as a button. */
export function ServerActions({
  node,
  compact,
  onPage = false,
}: {
  node: NodeView
  compact?: boolean
  /** On the server's own page. */
  onPage?: boolean
}) {
  const [open, setOpen] = useState<NodeOpen>()
  const close = () => setOpen(undefined)
  return (
    <div className={cn("relative flex shrink-0 items-center", onPage && "gap-2")}>
      <NodeShells node={node.name} compact={compact} variant={onPage ? "outline" : "ghost"} />
      {onPage ? <MaintainButton node={node} onOpen={setOpen} /> : null}
      <NodeMenu
        node={node}
        main={onPage ? (node.cordoned ? "end" : "maintain") : undefined}
        onOpen={setOpen}
      />
      {open === "yaml" ? (
        <ServerYaml server={node.name} onClose={close} />
      ) : open ? (
        <NodeDialog key={open} node={node} open={open} onOpen={setOpen} onClose={close} />
      ) : null}
    </div>
  )
}

function ServerYaml({ server, onClose }: { server: string; onClose: () => void }) {
  const t = useT()
  const read = useQuery(nodeManifestQuery(server))
  return (
    <Frame
      wide
      title={t("node.yamlOf", server)}
      onClose={onClose}
      footer={
        <Button variant="outline" size="sm" onClick={onClose}>
          {t("common.close")}
        </Button>
      }
    >
      {read.isPending ? (
        <LoadingRows label={t("common.loading")} rows={4} />
      ) : read.isError ? (
        <Problem error={read.error} />
      ) : (
        <YamlBlock yaml={read.data.yaml} label={t("node.yamlOf", server)} />
      )}
    </Frame>
  )
}

/** An address that one click copies. */
export function CopyAddress({ address }: { address: string }) {
  const t = useT()
  const { copied, copy } = useCopied()
  const action = copied ? t("common.copied") : t("common.copy")
  return (
    <Tooltip content={action}>
      <button
        type="button"
        className="rounded-sm type-mono text-main hover:underline"
        aria-label={`${action} ${address}`}
        onClick={() => void copy(address)}
        translate="no"
      >
        {address}
      </button>
    </Tooltip>
  )
}

export const ROOMS = ["cpu", "memory", "disk"] as const
type Room = (typeof ROOMS)[number]

export function useFillText() {
  const t = useT()
  const { cores, memoryPair, percent } = useQuantityFormat()
  const amounts = (room: Room, { amount, whole }: Fill) =>
    room === "cpu"
      ? t("node.cpuOf", cores(amount), cores(whole))
      : t("node.bytesOf", ...memoryPair(amount, whole))
  const share = ({ basis, share: of }: Fill) =>
    basis === "used" ? percent(of) : t("cluster.reservedShare", percent(of))
  return { amounts, share }
}

/** The colour of a share in text. */
export function fullTone(node: NodeView, room: Room, fill: Fill) {
  const health = fillShows(node, room, fill)
  if (health === "fail") return "text-fail-strong"
  return health === "warn" ? "text-warn-strong" : undefined
}

/** How full a room of a node is. The bar colours itself by share, so its limits stand for what the
 * server says. */
export function FillBar({
  node,
  room,
  fill,
  segments,
}: {
  node: NodeView
  room: Room
  fill?: Fill
  segments: number
}) {
  const health = fill && fillShows(node, room, fill)
  return (
    <SegmentedBar
      value={fill?.share ?? 0}
      segments={segments}
      warning={health === "warn" ? 0 : Infinity}
      severe={health === "fail" ? 0 : Infinity}
    />
  )
}

/** CPU, memory and disk as bars. A figure nobody measured is a dash, never zero. */
export function ServerMeters({ node }: { node: NodeView }) {
  const t = useT()
  const text = useFillText()
  return (
    <dl className="grid grid-cols-server-meters items-center gap-x-3 gap-y-1.5 type-meta">
      {ROOMS.map((room) => {
        const fill = nodeFill(node, room)
        return (
          <div key={room} className="contents">
            <dt className="text-secondary">{t(`cluster.${room}`)}</dt>
            <dd>
              <FillBar node={node} room={room} fill={fill} segments={32} />
            </dd>
            <dd className="text-right text-main tabular-nums">
              {fill ? (
                <>
                  {text.share(fill)}
                  <span className="sr-only">
                    {t("common.sep")}
                    {text.amounts(room, fill)}
                  </span>
                </>
              ) : (
                <NotMeasured />
              )}
            </dd>
          </div>
        )
      })}
    </dl>
  )
}

export function NotMeasured() {
  const t = useT()
  return (
    <span className="text-secondary">
      <span aria-hidden="true">—</span>
      <span className="sr-only">{t("node.notRead")}</span>
    </span>
  )
}
