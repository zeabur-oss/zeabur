// What a server's row on the home page and in the cluster share.
import { Link } from "@tanstack/react-router"

import { useT } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
import { cn } from "@/lib/utils"
import type { Fill } from "@/model/node-health"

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
export type Room = (typeof ROOMS)[number]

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

export function NotMeasured() {
  const t = useT()
  return (
    <span className="text-secondary">
      <span aria-hidden="true">—</span>
      <span className="sr-only">{t("node.notRead")}</span>
    </span>
  )
}
