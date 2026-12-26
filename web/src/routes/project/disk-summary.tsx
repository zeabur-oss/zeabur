// The line over the disks: the ones that are full, or the room of the one server they all share.
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Link } from "@tanstack/react-router"

import { useClusterAdmin } from "@/components/gate"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
import { fullDisks, sharedServer, type ProjectDisk } from "@/model/project-disks"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"

export function DiskSummary({
  disks,
  nameOf,
  canExpand,
  onExpand,
}: {
  disks: ProjectDisk[]
  nameOf: (shown: ProjectDisk) => string
  canExpand: (shown: ProjectDisk) => boolean
  onExpand: (key: string) => void
}) {
  const server = sharedServer(disks)
  if (server !== undefined) return <ServerRoom disks={disks} server={server} />
  const full = fullDisks(disks)
  return full.length > 0 ? (
    <FullDisks full={full} nameOf={nameOf} canExpand={canExpand} onExpand={onExpand} />
  ) : null
}

function FullDisks({
  full,
  nameOf,
  canExpand,
  onExpand,
}: {
  full: ProjectDisk[]
  nameOf: (shown: ProjectDisk) => string
  canExpand: (shown: ProjectDisk) => boolean
  onExpand: (key: string) => void
}) {
  const t = useT()
  const out = full.every(({ disk }) => disk.fill && disk.fill.takenBytes >= disk.fill.capacityBytes)
  const next = full.find(canExpand)
  const names = t("common.list", full.map(nameOf))
  const hint = out ? t("data.fullHint") : t("data.almostFullHint")
  return (
    <Card>
      <ListRow
        as="div"
        leading={<StatusDot health="fail" />}
        title={out ? t("data.full", names) : t("data.almostFull", names)}
        description={next ? hint : t("data.cannotExpand", hint)}
        actions={
          next ? <Button onClick={() => onExpand(next.key)}>{t("data.expand")}</Button> : null
        }
      />
    </Card>
  )
}

function ServerRoom({ disks, server }: { disks: ProjectDisk[]; server: string }) {
  const t = useT()
  const { memory } = useQuantityFormat()
  const admin = useClusterAdmin()
  const fill = disks.find(({ disk }) => disk.fill)?.disk.fill
  return (
    <Card>
      <ListRow
        as="div"
        leading={<StatusDot health={fill?.health ?? "idle"} />}
        title={
          fill
            ? t("data.serverLeft", memory(fill.capacityBytes - fill.takenBytes))
            : t("data.serverShared", server)
        }
        description={
          fill
            ? t("data.serverUse", memory(fill.takenBytes), memory(fill.capacityBytes))
            : undefined
        }
        actions={
          admin ? (
            <Link
              to="/cluster/servers/$server"
              params={{ server }}
              className={buttonVariants({ variant: "secondary" })}
            >
              {t("data.viewServer")}
            </Link>
          ) : null
        }
      />
    </Card>
  )
}
