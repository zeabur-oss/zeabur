// The disks of a project: what is full, what no Pod uses, and one action on each.
import { FilterField } from "@/components/filter-field"
import { DiskResults } from "@/components/disks/results"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { useGate } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { UnreadKinds } from "@/components/refused"
import { VolumeUseMissing } from "@/components/volume-use"
import { useT } from "@/i18n"
import { diskName, sharedServer, type ListedDisk } from "@/model/project-disks"
import { serviceTitle, type Project } from "@/model/service"
import { DiskList } from "@/components/disks/list"
import { OpenedDisk } from "@/components/disks/opened"
import { DiskSummary } from "@/routes/project/disk-summary"
import { useProjectDisks } from "@/components/disks/use-project-disks"

/** From this many disks on there is a filter. */
const FILTERED = 8

export function Disks({
  project,
  data,
  unreadable,
}: {
  project: string
  data: Project
  unreadable: Schemas.Status[]
}) {
  const t = useT()
  const read = useProjectDisks(project, data, unreadable)
  const gate = useGate(project, "changeServices")
  const [selected, setSelected] = useState<{ key: string; open: boolean }>()
  const nameOf = (shown: ListedDisk) => diskName(shown, serviceTitle)
  const { found, filter, query, clear } = useFilter(read.disks, nameOf)
  if (read.pending) return <LoadingRows label={t("common.loading")} rows={4} />
  const { disks } = read
  const onOpen = (key: string) => setSelected({ key, open: true })
  const opened = disks.find((d) => d.key === selected?.key)
  return (
    <>
      <Unread read={read} />
      <DiskSummary
        disks={disks}
        nameOf={nameOf}
        canExpand={(shown) =>
          gate.open &&
          shown.kind === "service" &&
          shown.users[0]?.kind !== "Job" &&
          shown.disk.storageClass?.allowExpansion !== false
        }
        onExpand={onOpen}
      />
      {filter}
      <DiskResults
        total={disks.length}
        found={found.length}
        complete={read.complete}
        none={{ title: t("data.none"), text: t("data.noneHint") }}
        query={query}
        onClear={clear}
      >
        <DiskList
          disks={found}
          nameOf={nameOf}
          shared={sharedServer(disks) !== undefined}
          at={() => ({ project })}
          onOpen={(shown) => onOpen(shown.key)}
        />
      </DiskResults>
      {disks.length > 0 ? <VolumeUseMissing reason={read.missing} /> : null}
      {opened && selected ? (
        <OpenedDisk
          key={opened.key}
          shown={opened}
          project={project}
          services={data.services}
          storage={read.storage}
          missing={read.missing}
          mayChange={gate.open}
          open={selected.open}
          onClose={() => setSelected({ key: selected.key, open: false })}
        />
      ) : null}
    </>
  )
}

/** The disks that match what is typed. The field stays while it holds text. */
function useFilter(disks: readonly ListedDisk[], nameOf: (shown: ListedDisk) => string) {
  const t = useT()
  const [query, setQuery] = useState("")
  const needle = query.trim().toLowerCase()
  return {
    query,
    clear: () => setQuery(""),
    found: disks.filter((shown) => !needle || searched(shown, nameOf).includes(needle)),
    filter:
      disks.length >= FILTERED || query ? (
        <FilterField wide value={query} onChange={setQuery} label={t("data.filter")} slash />
      ) : null,
  }
}

const searched = (shown: ListedDisk, nameOf: (shown: ListedDisk) => string) =>
  [
    nameOf(shown),
    ...shown.disk.claims,
    ...(shown.kind === "service" ? [shown.mount.mountPath, ...shown.users.map((s) => s.name)] : []),
  ]
    .join(" ")
    .toLowerCase()

/** A read that failed is said, so that a short list is not taken for all of them. */
function Unread({ read }: { read: ReturnType<typeof useProjectDisks> }) {
  const t = useT()
  return (
    <>
      {read.error ? <Problem error={read.error} /> : null}
      <UnreadKinds errors={read.refusals} />
      {read.complete ? null : <p className="type-body text-secondary">{t("data.unread")}</p>}
    </>
  )
}
