import { Facts, Fact } from "@zeabur-oss/design-system/components/facts"
import type { ReactNode } from "react"

import { failureWords, missingCopies, placeWords, useRoom } from "@/components/disks/words"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import type { Disk } from "@/model/disk"
import type { MissingReason } from "@/model/volume-use"

const Second = ({ children }: { children: ReactNode }) => (
  <span className="w-full text-secondary">{children}</span>
)

/** What is known about one disk, the same on every page that opens it. */
export function DiskFacts({
  disk,
  usedBy,
  missing,
  children,
}: {
  disk: Disk
  usedBy: string
  /** Why its use is not known. */
  missing?: MissingReason
  /** More rows, such as its backup. */
  children?: ReactNode
}) {
  const t = useT()
  const { room, health, detail, note } = useRoom()(disk)
  const replicas = disk.claims.length
  return (
    <Facts>
      <Fact label={t("disk.fact.room")}>
        <span className="flex items-baseline gap-2">
          <StatusDot health={health} className="shrink-0" />
          {room}
        </span>
        {detail ? <Second>{detail}</Second> : null}
        {note ? <Second>{note}</Second> : null}
        {!disk.fill && !disk.unlimited && missing ? (
          <Second>{t(`volume.state.${missing}`)}</Second>
        ) : null}
      </Fact>
      <Fact label={t("disk.fact.usedBy")}>{usedBy}</Fact>
      {disk.place ? (
        <Fact label={t("disk.fact.place")}>
          {placeWords(t, disk.place)}
          {[missingCopies(t, disk.place), failureWords(t, disk.place)].map((line) =>
            line ? <Second key={line}>{line}</Second> : null,
          )}
        </Fact>
      ) : null}
      {replicas > 1 ? (
        <Fact label={t("disk.fact.replicas")}>
          {t("disk.eachReplica", replicas, disk.fill !== undefined && !disk.unlimited)}
        </Fact>
      ) : null}
      {children}
    </Facts>
  )
}
