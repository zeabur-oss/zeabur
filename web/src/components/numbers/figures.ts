// What the numbers of a service and of a store are both written with.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import { type Schemas } from "@/api/client"
import { volumesQuery } from "@/api/queries/storage"
import { useAsOf } from "@/components/freshness"
import type { Figure } from "@/components/numbers/numbers"
import { useKept } from "@/components/numbers/use-kept"
import { useI18n, useT } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
import { isNotInstalled, isRefused, listItems, unreadError } from "@/lib/status"
import type { Disk } from "@/model/disk"
import { settled, type NumberFacts, type Slot } from "@/model/overview-numbers"

/** What the person may not read, or nothing collects, is as if it did not exist. */
export const isAbsent = (error: Schemas.Status | null | undefined) =>
  isNotInstalled(error) || isRefused(error)

/** How full the disks are, by the metrics store. */
export function useFills(project: string, enabled: boolean) {
  const query = useQuery({ ...volumesQuery(project), enabled })
  const { data, since } = useKept(query, ({ volumes }) => !unreadError(volumes))
  const state = () => {
    if (!enabled) return "none"
    if (data) return "known"
    if (query.data) return isAbsent(unreadError(query.data.volumes)) ? "none" : "unread"
    return query.isError ? "unread" : "loading"
  }
  return { items: listItems(data?.volumes) ?? [], since, state: state() } as const
}

export type Fills = ReturnType<typeof useFills>

/** Whether there is something to say of a disk. */
export const diskState = ({ state }: Fills, disk?: Disk): NumberFacts["disk"] => {
  if (state === "loading") return "loading"
  return state === "unread" || disk?.fill || disk?.size ? "known" : "none"
}

/** The numbers, which keep their places once they are known. */
export function useSettled(now: Slot[] | undefined) {
  const [slots, setSlots] = useState<Slot[]>()
  const next = settled(slots, now)
  if (next?.join() !== slots?.join()) setSlots(next)
  return next
}

/** How many replicas of a store are ready. */
export function useReadyFigure() {
  const { t, locale } = useI18n()
  const count = (n: number) => t("numbers.count", new Intl.NumberFormat(locale).format(n))
  return (ready: number, desired: number): Figure => ({
    id: "ready",
    label: t("numbers.ready"),
    value: count(ready),
    note: t("numbers.of", count(desired)),
  })
}

/** How much of a disk is used, or its size while that is not measured. */
export function useStorageFigure() {
  const t = useT()
  const asOf = useAsOf()
  const { memory, amount } = useQuantityFormat()
  const measured = (
    { takenBytes, capacityBytes, replicas, health }: NonNullable<Disk["fill"]>,
    unlimited: boolean | undefined,
    since: number | undefined,
  ): Omit<Figure, "id"> => {
    const whole = memory(capacityBytes)
    const said = since ? asOf(since) : t("numbers.of", whole)
    return {
      label: t("tab.storage"),
      value: memory(takenBytes),
      note: unlimited && !since ? t("numbers.ofServerDisk", whole) : said,
      short: said,
      hint: replicas > 1 ? t("volume.fullestOf", memory(takenBytes), replicas) : undefined,
      tone: health === "fail" ? "fail" : undefined,
    }
  }
  return (disk: Disk | undefined, { state, since }: Fills): Figure => {
    const id = "storage"
    if (state === "unread")
      return {
        id,
        label: t("tab.storage"),
        value: t("numbers.unread"),
        tone: "quiet",
        note: t("numbers.storeFailed"),
      }
    if (disk?.fill) return { id, ...measured(disk.fill, disk.unlimited, since) }
    return {
      id,
      label: t("numbers.diskSize"),
      value: disk?.size ? amount(disk.size, "bytes") : t("disk.room.unknown"),
    }
  }
}
