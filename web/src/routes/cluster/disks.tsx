// Cluster → Disks: which server runs out of space, and which disks are on it.
import { useQuery } from "@tanstack/react-query"
import { useNavigate, useSearch } from "@tanstack/react-router"
import { useState } from "react"

import { nodesQuery } from "@/api/queries"
import { useGate } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { RefusedKinds } from "@/components/refused"
import { VolumeUseMissing } from "@/components/volume-use"
import { useT } from "@/i18n"
import { isOn } from "@/model/disk"
import { diskName, sharedServer } from "@/model/project-disks"
import { serviceTitle } from "@/model/service"
import { DiskFilters } from "@/routes/cluster/disk-filters"
import { DiskWarnings, ServerRooms, serverDisks } from "@/routes/cluster/disks-head"
import { ClusterFrame } from "@/routes/cluster/frame"
import { useClusterDisks, type ClusterDisk } from "@/routes/cluster/use-cluster-disks"
import { DiskList } from "@/routes/project/disk-list"
import { OpenedDisk } from "@/routes/project/disk-opened"
import { DiskResults } from "@/routes/project/disks"
import type { ClusterDisksSearch } from "@/routes/search"

export function ClusterDisksPage() {
  return (
    <ClusterFrame tab="disks">
      <Disks />
    </ClusterFrame>
  )
}

const nameOf = (shown: Parameters<typeof diskName>[0]) => diskName(shown, serviceTitle)

function Disks() {
  const nodes = useQuery(nodesQuery)
  const navigate = useNavigate({ from: "/cluster/disks" })
  const servers = serverDisks(nodes.data?.items ?? [])
  const choose = (server: string) => {
    void navigate({ search: (s) => ({ ...s, server, unused: undefined }), replace: true })
    document.getElementById("disk-all")?.scrollIntoView({ block: "start" })
  }
  return (
    <>
      <DiskWarnings choose={servers.length > 1 ? choose : undefined} />
      <ServerRooms servers={servers} />
      <AllDisks servers={servers.map((s) => s.name)} />
    </>
  )
}

const searched = (shown: ClusterDisk) =>
  [
    nameOf(shown),
    shown.title ?? "",
    ...shown.disk.claims,
    ...(shown.kind === "service" ? [shown.mount.mountPath, ...shown.users.map((u) => u.name)] : []),
  ]
    .join(" ")
    .toLowerCase()

function matching(disks: ClusterDisk[], { q, server, unused }: ClusterDisksSearch) {
  const needle = q?.trim().toLowerCase()
  return disks.filter(
    (d) =>
      (!needle || searched(d).includes(needle)) &&
      (!server || isOn(d.disk.place, server)) &&
      (!unused || d.kind === "unused"),
  )
}

function AllDisks({ servers }: { servers: string[] }) {
  const t = useT()
  const read = useClusterDisks()
  const search = useSearch({ from: "/cluster/disks" })
  const navigate = useNavigate()
  const [selected, setSelected] = useState<{ disk: ClusterDisk; open: boolean }>()
  if (read.pending) return <LoadingRows label={t("common.loading")} rows={4} />
  const { disks } = read
  const found = matching(disks, search)
  // The drawer follows what is read now, not what was read when it opened.
  const opened = disks.find(
    (d) => d.project === selected?.disk.project && d.key === selected.disk.key,
  )
  return (
    <section aria-labelledby="disk-all" className="flex min-w-0 flex-col gap-3">
      <DiskFilters
        servers={servers}
        unused={disks.filter((d) => d.kind === "unused").length}
        search={search}
      />
      <Unread read={read} />
      <DiskResults
        total={disks.length}
        found={found.length}
        complete={read.complete}
        none={{ title: t("disk.cluster.none") }}
        query={search.q}
        onClear={() => void navigate({ to: "/cluster/disks", replace: true })}
      >
        <DiskList
          disks={found}
          nameOf={nameOf}
          shared={sharedServer(disks) !== undefined}
          projects
          at={({ project, title, component }) => ({
            project,
            component,
            label: title ?? t("disk.cluster.component"),
          })}
          onOpen={(disk) => setSelected({ disk, open: true })}
        />
      </DiskResults>
      {disks.length > 0 ? <VolumeUseMissing reason={read.missing} /> : null}
      {opened && selected ? (
        <Opened
          key={`${opened.project}/${opened.key}`}
          shown={opened}
          read={read}
          open={selected.open}
          onClose={() => setSelected({ disk: selected.disk, open: false })}
        />
      ) : null}
    </section>
  )
}

/** A read that failed is said, so that a short list is not taken for all of them. */
function Unread({ read }: { read: ReturnType<typeof useClusterDisks> }) {
  const t = useT()
  return (
    <>
      {read.error ? <Problem error={read.error} /> : null}
      <RefusedKinds errors={read.refusals} line />
      {read.complete ? null : <p className="type-body text-secondary">{t("data.unread")}</p>}
      {read.partial ? (
        <p className="type-body text-secondary">{t("disk.cluster.partial")}</p>
      ) : null}
    </>
  )
}

function Opened({
  shown,
  read,
  open,
  onClose,
}: {
  shown: ClusterDisk
  read: ReturnType<typeof useClusterDisks>
  open: boolean
  onClose: () => void
}) {
  const gate = useGate(shown.project, "changeServices")
  const mine = read.of(shown.project)
  return (
    <OpenedDisk
      shown={shown}
      project={shown.project}
      storage={mine?.storage}
      missing={mine?.missing}
      mayChange={gate.open}
      open={open}
      onClose={onClose}
    />
  )
}
