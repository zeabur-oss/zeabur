// One object store the SeaweedFS Operator runs, with a service's tabs: how it is and its buckets,
// its pods' logs and events, how to reach it, its files, and its settings.
import { useQuery } from "@tanstack/react-query"
import { getRouteApi } from "@tanstack/react-router"
import type { ReactNode } from "react"
import FolderIcon from "~icons/ph/folder"
import GearSixIcon from "~icons/ph/gear-six"
import HardDrivesIcon from "~icons/ph/hard-drives"
import InfoIcon from "~icons/ph/info"
import PlugsConnectedIcon from "~icons/ph/plugs-connected"
import TextAlignLeftIcon from "~icons/ph/text-align-left"

import { isUnread } from "@/api/client"
import { objectStorageQuery } from "@/api/queries"
import { Column, MissingIn } from "@/components/page"
import { Problem } from "@/components/problem"
import { UnreadKinds } from "@/components/refused"
import { useNameEdit } from "@/components/rename"
import { BarState } from "@/components/status"
import { useT } from "@/i18n"
import { needsAttention } from "@/model/service"
import type { Icon } from "@/lib/icon"
import { dbWord } from "@/model/databases"
import {
  connectable,
  deleteObjectStorage,
  endpointOf,
  storeEventObjects,
  storeRef,
  type ObjectStorage,
} from "@/model/object-storage"
import { useEventsAbout } from "@/components/events"
import { StoreConnection } from "@/routes/object-storage/connection"
import { BucketFilesTab, type BucketAt } from "@/routes/object-storage/files"
import { StoreOverview } from "@/routes/object-storage/overview"
import { ObjectStorageSettings, storeRenaming } from "@/routes/object-storage/settings"
import { objectStorageTabs, type ObjectStorageTab } from "@/lib/page-places"
import { BarAddress, BarAside, StoreSince } from "@/components/store/bar"
import {
  StoreMenu,
  StoreShell,
  useStoreKind,
  useStorePage,
  type ShellTab,
  YamlItem,
} from "@/components/store/shell"
import { MemberLogs } from "@/components/logs/member-logs"

const route = getRouteApi("/projects/$project/object-storage/$name")

const tabIcons: Record<ObjectStorageTab, Icon> = {
  overview: InfoIcon,
  connection: PlugsConnectedIcon,
  files: FolderIcon,
  logs: TextAlignLeftIcon,
  settings: GearSixIcon,
}

const tabLabel = {
  overview: "tab.overview",
  connection: "tab.connection",
  files: "tab.files",
  logs: "tab.logs",
  settings: "tab.settings",
} as const

export function ObjectStoragePage() {
  const t = useT()
  const { project, name } = route.useParams()
  const query = useQuery(objectStorageQuery(project))
  if (isUnread(query))
    return (
      <Column>
        <Problem error={query.error} what={t("s3.title")} />
      </Column>
    )
  if (!query.data) return null
  const store = query.data.items.find((s) => s.name === name)
  const { error, errors } = query.data
  const unread = error && !errors.length ? [error] : errors
  if (!store)
    return (
      <Column>
        {unread.length > 0 ? (
          <UnreadKinds errors={unread} />
        ) : (
          <MissingIn project={project} title={t("s3.notFound")} />
        )}
      </Column>
    )
  return <Body key={store.name} project={project} store={store} updatedAt={query.dataUpdatedAt} />
}

function Body({
  project,
  store,
  updatedAt,
}: {
  project: string
  store: ObjectStorage
  updatedAt: number
}) {
  const t = useT()
  const search = route.useSearch()
  const navigate = route.useNavigate()
  const openFiles = (at: BucketAt) => void navigate({ search: { tab: "files", ...at }, hash: "" })
  const page = useStorePage(project, search.tab, objectStorageTabs)
  const { tab, gates, unreadable, deleter, setTab, setPod, setPrevious } = page
  const edit = useNameEdit(project, storeRenaming(store))
  const kind = useStoreKind(`${t("s3.engine")}${store.version ? ` ${store.version}` : ""}`, store)
  const about = storeEventObjects(store)
  const events = useEventsAbout(project, about)
  const entry = (id: ObjectStorageTab, render: () => ReactNode): ShellTab<ObjectStorageTab> => ({
    id,
    icon: tabIcons[id],
    label: t(id === "logs" ? page.logsLabel : tabLabel[id]),
    keepMounted: page.keepMounted(id),
    render,
  })
  const planDelete = () =>
    deleter.plan({
      title: t("title.delete", "Seaweed", store.name),
      changes: deleteObjectStorage(store),
    })
  return (
    <StoreShell
      icon={<HardDrivesIcon aria-hidden="true" className="size-5" />}
      edit={edit}
      state={<BarState health={store.status.health} word={t(dbWord(store.status))} />}
      since={<StoreSince store={store} />}
      failing={needsAttention(store.status)}
      address={
        <>
          {store.httpsOnly ? null : (
            <BarAddress text={endpointOf(connectable(store).connection)} mono />
          )}
          <BarAside>{kind}</BarAside>
        </>
      }
      tab={tab}
      tabs={[
        entry("overview", () => (
          <StoreOverview
            project={project}
            store={store}
            events={events}
            onTab={setTab}
            onEvents={page.openEvents}
            onFiles={(bucket) => openFiles({ bucket })}
          />
        )),
        entry("logs", () => (
          <MemberLogs
            project={project}
            source={{ name: store.name, pods: store.pods, containers: [] }}
            pod={search.pod}
            onPodChange={setPod}
            previous={search.previous}
            onPreviousChange={setPrevious}
            about={about}
            unreadable={unreadable}
            showsEvents={search.source === "events"}
            onSource={page.setSource}
          />
        )),
        entry("connection", () => <StoreConnection project={project} store={store} />),
        entry("files", () => (
          <BucketFilesTab
            project={project}
            store={store}
            bucket={search.bucket}
            prefix={search.prefix}
            file={search.file}
            onOpen={openFiles}
            onOverview={() => setTab("overview")}
          />
        )),
        entry("settings", () => (
          <ObjectStorageSettings project={project} store={store} onDelete={planDelete} />
        )),
      ]}
      tabsLabel={t("s3.tabs")}
      onTab={setTab}
      actions={
        <StoreMenu
          project={project}
          updatedAt={updatedAt}
          edit={edit}
          copy={`seaweeds/${store.name}`}
          deleteGate={gates("changeObjectStorage")}
          deleteLabel={t("s3.delete")}
          onDelete={planDelete}
        >
          <YamlItem project={project} root={storeRef(store)} />
        </StoreMenu>
      }
    >
      {deleter.dialog}
    </StoreShell>
  )
}
