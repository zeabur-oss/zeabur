// Cluster → Disks: which server runs out of space, and which disks are on it.
import { listRowLinkVariants } from "@zeabur-oss/design-system/variants/list-row"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"
import { FoldedRows } from "@/components/folded"
import { hashKey, useQuery } from "@tanstack/react-query"
import { Link, useNavigate, useSearch } from "@tanstack/react-router"
import { useState } from "react"

import { toProblem, isUnread, shownData, type Schemas } from "@/api/client"
import { clusterDisksQuery, nodesQuery, projectsQuery } from "@/api/queries"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { UnreadKinds } from "@/components/refused"
import { VolumeUseMissing } from "@/components/volume-use"
import { useT } from "@/i18n"
import { unreadError } from "@/lib/status"
import { clusterDisks, type ClusterDisk } from "@/model/cluster-disks"
import { isOn } from "@/model/disk"
import { projectTitle, readable } from "@/model/project"
import { diskName, sharedServer, withoutPod } from "@/model/project-disks"
import { serviceTitle } from "@/model/service"
import { missingReason } from "@/model/volume-use"
import { DiskFilters } from "@/routes/cluster/disk-filters"
import { DiskOfProject } from "@/routes/cluster/disk-of-project"
import { DiskWarnings, ServerRooms, serverDisks } from "@/routes/cluster/disks-head"
import { ClusterFrame } from "@/routes/cluster/frame"
import { DiskList } from "@/routes/project/disk-list"
import { DiskResults } from "@/routes/project/disks"
import type { ClusterDisksSearch } from "@/routes/search"

/** More projects than this fold. */
const PROJECTS = 10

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
  const query = useQuery(clusterDisksQuery)
  const disks = shownData(query)?.disks
  const navigate = useNavigate({ from: "/cluster/disks" })
  const servers = serverDisks(nodes.data?.items ?? [])
  const choose = (server: string) => {
    void navigate({ search: (s) => ({ ...s, server, withoutPod: undefined }), replace: true })
    document.getElementById("disk-all")?.scrollIntoView({ block: "start" })
  }
  if (
    isUnread(nodes) &&
    isUnread(query) &&
    hashKey([toProblem(nodes.error)]) === hashKey([toProblem(query.error)])
  )
    return <Problem error={query.error} />
  const chooses = servers.length > 1 && !unreadError(disks)
  return (
    <>
      <DiskWarnings choose={chooses ? choose : undefined} />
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

/** Whether it is known of each disk without a service or database if a Pod mounts it. */
const podsRead = (disks: readonly ClusterDisk[]) =>
  disks.every((d) => d.component || d.kind !== "other" || d.mounted !== undefined)

function matching(disks: ClusterDisk[], { q, server, ...only }: ClusterDisksSearch) {
  const needle = q?.trim().toLowerCase()
  return disks.filter(
    (d) =>
      (!needle || searched(d).includes(needle)) &&
      (!server || isOn(d.disk.place, server)) &&
      (!only.withoutPod || withoutPod(d)),
  )
}

function AllDisks({ servers }: { servers: string[] }) {
  const t = useT()
  const query = useQuery(clusterDisksQuery)
  if (query.isPending) return <LoadingRows label={t("common.loading")} rows={4} />
  if (isUnread(query)) return <Problem error={query.error} />
  const { data } = query
  return "error" in data.disks ? (
    <ByProject />
  ) : (
    <DiskTable servers={servers} read={data} rows={data.disks.items} />
  )
}

function DiskTable({
  servers,
  read,
  rows,
}: {
  servers: string[]
  read: Schemas.ClusterDisks
  rows: Schemas.ClusterDisk[]
}) {
  const t = useT()
  const search = useSearch({ from: "/cluster/disks" })
  const navigate = useNavigate()
  const [selected, setSelected] = useState<{ disk: ClusterDisk; open: boolean }>()
  const disks = clusterDisks(rows, read.classes)
  const found = matching(disks, search)
  const measurable = disks.filter(({ disk }) => !disk.unlimited).map(({ disk }) => disk.fill)
  const usage = read.usageError ? { error: read.usageError } : { items: [] }
  return (
    <Section
      id="disk-all"
      title={t("disk.cluster.all")}
      action={
        <DiskFilters
          servers={servers}
          withoutPod={podsRead(disks) ? disks.filter(withoutPod).length : undefined}
          search={search}
        />
      }
    >
      <Unread read={read} />
      <DiskResults
        total={disks.length}
        found={found.length}
        complete={!read.partial}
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
      {disks.length > 0 ? <VolumeUseMissing reason={missingReason(usage, measurable)} /> : null}
      {selected ? (
        <DiskOfProject
          key={`${selected.disk.project}/${selected.disk.key}`}
          shown={selected.disk}
          name={nameOf(selected.disk)}
          open={selected.open}
          onClose={() => setSelected({ ...selected, open: false })}
        />
      ) : null}
    </Section>
  )
}

/** A list that was refused or cut is said. */
function Unread({ read }: { read: Schemas.ClusterDisks }) {
  const t = useT()
  return (
    <>
      <UnreadKinds errors={read.errors} />
      {read.partial ? (
        <p className="type-body text-secondary">{t("disk.cluster.partial")}</p>
      ) : null}
    </>
  )
}

/** For someone who may not list the disks of every project at once: the way to each project's. */
function ByProject() {
  const t = useT()
  const query = useQuery(projectsQuery)
  const projects = readable(shownData(query)?.items ?? []).filter((p) => p.adopted)
  return (
    <>
      <p className="type-body text-secondary">{t("disk.cluster.refused")}</p>
      {isUnread(query) ? (
        <Problem error={query.error} />
      ) : query.isPending ? (
        <LoadingRows label={t("common.loading")} rows={2} />
      ) : projects.length > 0 ? (
        <Section id="disk-projects" title={t("disk.cluster.byProject")}>
          <Card>
            <FoldedRows items={projects} limit={PROJECTS} keyOf={(project) => project.name}>
              {(project) => (
                <ListRow
                  title={
                    <Link
                      to="/projects/$project/data"
                      params={{ project: project.name }}
                      data-slot="row-link"
                      className={listRowLinkVariants()}
                      translate="no"
                    >
                      {projectTitle(project, project.name)}
                    </Link>
                  }
                />
              )}
            </FoldedRows>
          </Card>
        </Section>
      ) : null}
    </>
  )
}
