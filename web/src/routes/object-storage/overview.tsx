// An object store's Overview: how it stands, where to reach it, how full it is, and its buckets.
import { useQuery } from "@tanstack/react-query"
import { reading } from "@/api/client"
import { projectQuery } from "@/api/queries"
import { CopyButton } from "@/components/bits"
import { useReaders } from "@/components/connection"
import { useRoom } from "@/components/disks/words"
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
import { useGrowth } from "@/components/storage-class"
import { useT } from "@/i18n"
import { dbWord } from "@/model/databases"
import { onlyServer, survivesOne } from "@/model/disk"
import { connectable, endpointOf, type ObjectStorage } from "@/model/object-storage"
import { serviceTitle, type Event } from "@/model/service"
import { isFull } from "@/model/volume-use"
import { Buckets } from "@/routes/object-storage/buckets"
import type { ObjectStorageTab } from "@/routes/search"
import { Since } from "@/routes/service/status-card"
import { useOwnedDisk } from "@/routes/store/settings"
import { useLogsReadable } from "@/api/logs-access"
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
      <OneCopy {...shown} />
      <Warnings events={events} onEvents={onEvents} />
    </div>
  )
}

/** That its files are on one server, when they are. */
function OneCopy({ project, store }: Shown) {
  const t = useT()
  const { place } = useOwnedDisk(project, store)
  if (survivesOne(place) !== false) return null
  return <p className="type-meta text-secondary">{t("s3.oneCopy", onlyServer(place))}</p>
}

/** Whether a full disk stops the uploads of a store whose parts all run. */
function useDiskFull(project: string, store: ObjectStorage): boolean {
  const { fill } = useOwnedDisk(project, store)
  return store.status.word === "ready" && fill !== undefined && isFull(fill)
}

/** The state in words. A full disk stops uploads while every part runs. */
function Standing(shown: Shown) {
  const t = useT()
  const { project, store } = shown
  const full = useDiskFull(project, store)
  const ready = store.status.word === "ready"
  const since = !ready && store.message ? store.message : <Since of={store} />
  return (
    <OverviewState
      health={full ? "fail" : store.status.health}
      word={t(full ? "s3.full" : dbWord(store.status))}
      since={full ? t("s3.fullHint") : since}
      actions={<NextStep {...shown} full={full} />}
    />
  )
}

/** Logs, and more room for a full disk that can grow, else the files. */
function NextStep({ project, store, onTab, full }: Shown & { full: boolean }) {
  const t = useT()
  const logs = useLogsReadable(project)
  const { fixed } = useGrowth(project, store.storageClass)
  return (
    <>
      {logs ? (
        <Button variant="secondary" onClick={() => onTab("logs")}>
          {t("deployments.seeLogs")}
        </Button>
      ) : null}
      {full && !fixed ? (
        <Button onClick={() => onTab("settings")}>{t("data.expand")}</Button>
      ) : (
        <Button variant="secondary" onClick={() => onTab("files")}>
          {t("s3.browse")}
        </Button>
      )}
    </>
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

/** How full its disk is, or its size while that is not measured. The state already says when
 * it is full. */
function Space({ project, store, onTab }: Shown) {
  const t = useT()
  const { room, health, detail, note } = useRoom()(useOwnedDisk(project, store))
  const full = useDiskFull(project, store)
  return (
    <OverviewFact label={t("disk.fact.room")}>
      <LineButton onClick={() => onTab("settings")}>
        {health === "idle" ? null : <StatusDot health={health} />}
        <span className="tabular-nums">{detail ?? room}</span>
      </LineButton>
      {note && !full ? <p className="type-meta text-warn-strong">{note}</p> : null}
    </OverviewFact>
  )
}

/** The services that use it, by name. */
function UsedBy({ project, store, onTab }: Shown) {
  const t = useT()
  const readers = useReaders(project, connectable(store))
  const services = reading(useQuery(projectQuery(project)))
  return (
    <OverviewFact label={t("disk.fact.usedBy")}>
      <LineButton onClick={() => onTab("connection")}>
        {readers.length > 0
          ? t(
              "common.list",
              readers.map((r) => serviceTitle(r.service)),
            )
          : t(services.state === "failed" ? "components.usersUnread" : "connect.none")}
      </LineButton>
    </OverviewFact>
  )
}
