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

interface Room {
  room: string
  health: Health
  detail?: string
  note?: string
}

/** How much room a disk has, in one sentence, and how that stands. */
export function useRoom() {
  const t = useT()
  const { memory, amount, percent } = useQuantityFormat()
  const shared = ({ fill, place }: Disk, health: Health): Room => {
    const server = onlyServer(place)
    const room = t("disk.room.shared", server)
    if (!fill) return { room, health }
    return {
      room,
      health,
      detail: t("disk.serverUse", server, memory(fill.takenBytes), memory(fill.capacityBytes)),
      note: runsOut(health) ? t("disk.serverFull", server, percent(fill.share)) : undefined,
    }
  }
  const own = ({ fill, size, storageClass }: Disk, health: Health): Room => {
    if (!fill) return { room: size ? amount(size, "bytes") : t("disk.room.unknown"), health }
    const whole = memory(fill.capacityBytes)
    const full = fill.takenBytes >= fill.capacityBytes
    return {
      room: full ? t("disk.room.full", whole) : t("disk.room.used", memory(fill.takenBytes), whole),
      health,
      note: runsOut(health) ? t("volume.full", storageClass?.allowExpansion !== false) : undefined,
    }
  }
  return (disk: Disk): Room => (disk.unlimited ? shared : own)(disk, disk.fill?.health ?? "idle")
}

const runsOut = (health: Health) => health === "warn" || health === "fail"

/** A place a new disk can go, as a choice; `engine` keeps its own copy of the data in each of
 * several replicas. */
export function optionWords(t: Translate, { kind, storageClass }: PlaceOption, engine?: string) {
  const copies = storageClass.copies ?? undefined
  if (kind === "copies")
    return {
      label: t("disk.option.copies", copies),
      description: t(engine ? "disk.option.copiesAgain" : "disk.option.copiesHint", copies),
    }
  if (kind === "one")
    return {
      label: t(engine ? "disk.option.each" : "disk.option.one"),
      description: engine ? t("disk.option.eachHint", engine) : t("disk.option.oneHint"),
    }
  return {
    label: t("disk.option.other", storageClass.provisioner),
    description: t("disk.option.otherHint"),
  }
}
