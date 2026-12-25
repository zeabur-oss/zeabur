// An object store's Overview: how it stands, where to reach it, how full it is, and its buckets.
import WarningIcon from "~icons/ph/warning"

import { CopyButton } from "@/components/bits"
import { useReaders } from "@/components/connection"
import {
  FactValue,
  LineButton,
  OverviewCard,
  OverviewFact,
  OverviewFacts,
  OverviewState,
} from "@/components/overview-card"
import { Unusable } from "@/components/refused"
import { Mono } from "@/components/reveal"
import { StatusDot } from "@/components/status"
import { Warnings } from "@/components/store-detail"
import { VolumeFullNote } from "@/components/volume-use"
import { useT } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
import { dbWord } from "@/model/databases"
import { connectable, endpointOf, type ObjectStorage } from "@/model/object-storage"
import { serviceTitle, type Event } from "@/model/service"
import { isFull } from "@/model/volume-use"
import { Buckets } from "@/routes/object-storage/buckets"
import type { ObjectStorageTab } from "@/routes/search"
import { Since } from "@/routes/service/status-card"
import { useOwnedDisk } from "@/routes/store/settings"
import { useLogsReadable } from "@/api/logs-access"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"

interface Shown {
  project: string
  store: ObjectStorage
  onTab: (tab: ObjectStorageTab) => void
}

export function StoreOverview({
  events,
  onEvents,
  onFiles,
  ...shown
}: Shown & {
  events: Event[]
  onEvents: () => void
  onFiles: (bucket: string) => void
}) {
  const t = useT()
  const { project, store } = shown
  return (
    <div className="@container flex flex-col gap-5">
      <OverviewCard>
        <Standing {...shown} />
        <OverviewFacts>
          <Endpoint store={store} />
          <Space {...shown} />
          <UsedBy {...shown} />
        </OverviewFacts>
      </OverviewCard>
      <Unusable errors={store.errors} />
      <Buckets project={project} store={store} onFiles={onFiles} />
      <Alert variant="warn">
        <WarningIcon aria-hidden="true" />
        <AlertDescription>{t("s3.oneCopy")}</AlertDescription>
      </Alert>
      <Warnings events={events} onEvents={onEvents} />
    </div>
  )
}

/** The state in words, and what to do next. A full disk stops uploads while every part runs. */
function Standing({ project, store, onTab }: Shown) {
  const t = useT()
  const logs = useLogsReadable(project)
  const { fill } = useOwnedDisk(project, store)
  const ready = store.status.word === "ready"
  const full = ready && fill !== undefined && isFull(fill)
  return (
    <OverviewState
      health={full ? "fail" : store.status.health}
      word={full ? t("s3.full") : t(dbWord(store.status))}
      since={
        full ? t("s3.fullHint") : !ready && store.message ? store.message : <Since of={store} />
      }
      actions={
        <>
          {logs ? (
            <Button variant="secondary" onClick={() => onTab("logs")}>
              {t("deployments.seeLogs")}
            </Button>
          ) : null}
          {full ? (
            <Button onClick={() => onTab("settings")}>{t("data.expand")}</Button>
          ) : (
            <Button variant="secondary" onClick={() => onTab("files")}>
              {t("s3.browse")}
            </Button>
          )}
        </>
      }
    />
  )
}

function Endpoint({ store: { connection } }: { store: ObjectStorage }) {
  const t = useT()
  if (!connection) return null
  const endpoint = endpointOf(connection)
  return (
    <OverviewFact label={t("s3.endpoint")}>
      <FactValue>
        <Mono text={endpoint} />
        <CopyButton value={endpoint} of={t("s3.endpoint")} />
      </FactValue>
    </OverviewFact>
  )
}

/** How full its disk is, or its size while that is not measured. */
function Space({ project, store, onTab }: Shown) {
  const t = useT()
  const { memory, amount } = useQuantityFormat()
  const { fill } = useOwnedDisk(project, store)
  const size = store.storage ? amount(store.storage, "bytes") : "—"
  return (
    <OverviewFact label={t("disk.fact.room")}>
      <LineButton onClick={() => onTab("settings")}>
        {fill ? <StatusDot health={fill.health} /> : null}
        <span className="tabular-nums">
          {fill ? t("disk.room.used", memory(fill.takenBytes), memory(fill.capacityBytes)) : size}
        </span>
      </LineButton>
      {fill && !isFull(fill) ? <VolumeFullNote fill={fill} /> : null}
    </OverviewFact>
  )
}

/** The services that use it, by name. */
function UsedBy({ project, store, onTab }: Shown) {
  const t = useT()
  const readers = useReaders(project, connectable(store))
  return (
    <OverviewFact label={t("connect.used")}>
      <LineButton onClick={() => onTab("connection")}>
        {readers.length > 0
          ? t(
              "common.list",
              readers.map((r) => serviceTitle(r.service)),
            )
          : t("connect.none")}
      </LineButton>
    </OverviewFact>
  )
}
