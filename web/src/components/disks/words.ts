import { useT, type Translate } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
import { onlyServer, survivesOne, type Disk, type DiskPlace, type PlaceOption } from "@/model/disk"
import type { Health } from "@/model/service"

/** Where a disk's data is. */
export function placeWords(t: Translate, place: DiskPlace): string {
  switch (place.kind) {
    case "copies":
      // One left of several: the missing copies are said beside it.
      if (place.servers.length === 1) return t("disk.place.servers", place.servers.join(), 1)
      return place.servers.length > 0
        ? t("disk.place.copiesOn", t("common.list", place.servers))
        : t("disk.place.copies", place.wanted)
    case "servers":
      return t("disk.place.servers", t("common.list", place.servers), place.servers.length)
    case "oneServer":
      return t("disk.place.oneServer")
    case "firstUse":
      return t("disk.place.firstUse")
    case "anywhere":
      return t("disk.place.anywhere")
  }
}

/** What the failure of one server does to the data, when it is known. */
export function failureWords(t: Translate, place: DiskPlace): string | undefined {
  const survives = survivesOne(place)
  if (survives === undefined) return undefined
  return survives ? t("disk.survives") : t("disk.fails", onlyServer(place))
}

/** The copies that are missing, when some are. */
export const missingCopies = (t: Translate, place: DiskPlace): string | undefined =>
  place.kind === "copies" &&
  place.ready !== undefined &&
  place.wanted !== undefined &&
  place.ready < place.wanted
    ? t("disk.place.degraded", place.ready, place.wanted)
    : undefined

/** How much room a disk has, in one sentence, and how that stands. */
export function useRoom() {
  const t = useT()
  const { memory, amount, percent } = useQuantityFormat()
  return (disk: Disk): { room: string; health: Health; detail?: string; note?: string } => {
    const { fill } = disk
    const health = fill?.health ?? "idle"
    const near = health === "warn" || health === "fail"
    if (disk.unlimited) {
      const server = onlyServer(disk.place)
      return {
        room: t("disk.room.shared", server),
        health,
        detail:
          fill && t("disk.serverUse", server, memory(fill.takenBytes), memory(fill.capacityBytes)),
        note: near && fill ? t("disk.serverFull", server, percent(fill.share)) : undefined,
      }
    }
    const note = near ? t("volume.full", disk.storageClass?.allowExpansion !== false) : undefined
    if (!fill)
      return {
        room: disk.size ? amount(disk.size, "bytes") : t("disk.room.unknown"),
        health,
      }
    return {
      room:
        fill.takenBytes >= fill.capacityBytes
          ? t("disk.room.full", memory(fill.capacityBytes))
          : t("disk.room.used", memory(fill.takenBytes), memory(fill.capacityBytes)),
      health,
      note,
    }
  }
}

/** A place a new disk can go, as a choice. */
export function optionWords(t: Translate, { kind, storageClass }: PlaceOption) {
  const grows = storageClass.allowExpansion
  if (kind === "copies")
    return {
      label: t("disk.option.copies", storageClass.copies ?? undefined),
      description: t("disk.option.copiesHint", grows),
    }
  if (kind === "one") return { label: t("disk.option.one"), description: t("disk.option.oneHint") }
  return {
    label: t("disk.option.other", storageClass.provisioner),
    description: t("disk.option.otherHint"),
  }
}
