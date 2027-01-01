// What a server's row on the home page and in the cluster share.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import { nodesQuery } from "@/api/queries/nodes"
import { useT } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
import { cn } from "@/lib/utils"
import { barLimits, fillHealth, type Fill } from "@/model/node-health"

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

export const ROOMS = ["cpu", "memory", "disk"] as const
type Room = (typeof ROOMS)[number]

/** A fill of a node in words and colours. */
export function useFillText() {
  const t = useT()
  const thresholds = useQuery(nodesQuery).data?.thresholds
  const { cores, memoryPair, percent } = useQuantityFormat()
  const amounts = (room: Room, { amount, whole }: Fill) =>
    room === "cpu"
      ? t("node.cpuOf", cores(amount), cores(whole))
      : t("node.bytesOf", ...memoryPair(amount, whole))
  const share = ({ basis, share: of }: Fill) =>
    basis === "used" ? percent(of) : t("cluster.reservedShare", percent(of))
  const tone = (room: Room, fill: Fill) => {
    const health = fillHealth(thresholds, room, fill)
    return health === "fail"
      ? "text-fail-strong"
      : health === "warn"
        ? "text-warn-strong"
        : undefined
  }
  const limits = (room: Room, fill?: Fill) => barLimits(thresholds, room, fill?.basis)
  return { amounts, share, tone, limits }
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
