// An object store's Overview: how it stands, where to reach it, how full it is, and its buckets.
import { useQuery } from "@tanstack/react-query"
import { reading } from "@/api/client"
import { projectQuery } from "@/api/queries"
import { CopyButton, More } from "@/components/bits"
import { useReaders } from "@/components/connection"
import {
  FactValue,
  LineButton,
  OverviewCard,
  OverviewFact,
  OverviewFacts,
} from "@/components/overview-card"
import { Unusable } from "@/components/refused"
import { Mono } from "@/components/reveal"
import { StatusDot } from "@/components/status"
import { Warnings } from "@/components/store-detail"
import { useGrowth } from "@/components/storage-class"
import { useT } from "@/i18n"
import { onlyServer, survivesOne } from "@/model/disk"
import { connectable, endpointOf, type ObjectStorage } from "@/model/object-storage"
import { serviceTitle, type Event } from "@/model/service"
import { isFull } from "@/model/volume-use"
import { Buckets } from "@/routes/object-storage/buckets"
import type { ObjectStorageTab } from "@/lib/page-places"
import { NoticeRow } from "@/components/numbers/numbers"
import { DiskNotice, StoreNumbers } from "@/components/store/numbers"
import { useOwnedDisk } from "@/components/store/settings"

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
    <div className="@container">
      <div className="flex flex-col gap-4 @3xl:gap-5">
        <StoreNumbers project={project} store={store} desired={store.pods.length}>
          <Notices {...shown} />
        </StoreNumbers>
        <OverviewCard>
          <OverviewFacts>
            <Endpoint store={store} />
            <UsedBy {...shown} />
          </OverviewFacts>
        </OverviewCard>
        <Unusable errors={store.errors} />
        <Buckets project={project} store={store} onFiles={onFiles} />
        <OneCopy {...shown} />
        <Warnings events={events} onEvents={onEvents} />
      </div>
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

/** What the bar's state does not say: a full disk stops uploads while every part runs. */
function Notices({ project, store, onTab }: Shown) {
  const t = useT()
  const full = useDiskFull(project, store)
  const { fixed } = useGrowth(project, store.storageClass)
  const settings = () => onTab("settings")
  if (full)
    return (
      <NoticeRow
        dot={<StatusDot health="fail" />}
        action={fixed ? null : <More onClick={settings}>{t("data.expand")}</More>}
      >
        {t("s3.full")}
        <span className="block font-normal text-secondary">{t("s3.fullHint")}</span>
      </NoticeRow>
    )
  return (
    <>
      {store.status.word === "ready" || !store.message ? null : (
        <NoticeRow dot={<StatusDot health={store.status.health} />}>{store.message}</NoticeRow>
      )}
      <DiskNotice project={project} store={store} grows={!fixed} onOpen={settings} />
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
          : t(services.state === "failed" ? "s3.usersUnread" : "connect.none")}
      </LineButton>
    </OverviewFact>
  )
}
