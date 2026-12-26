import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import CaretDownIcon from "~icons/ph/caret-down"
import ListBulletsIcon from "~icons/ph/list-bullets"
import SquaresFourIcon from "~icons/ph/squares-four"

import { isUnread, type Schemas } from "@/api/client"
import { nodesQuery, upgradesQuery } from "@/api/queries"
import { Segmented } from "@/components/bits"
import { NothingFound } from "@/components/empty-page"
import { FilterField } from "@/components/filter-field"
import { Group } from "@/components/group"
import { LoadingRows } from "@/components/page"
import { useT, type Translate } from "@/i18n"
import { memoryOf } from "@/lib/amount"
import { useQuantityFormat } from "@/lib/quantity"
import { providerState } from "@/lib/status"
import { remembered } from "@/lib/stores"
import { cn } from "@/lib/utils"
import { diskShare, memoryUsed } from "@/model/node-health"
import { Forbidden, NotListed } from "@/routes/cluster/forbidden"
import { ApiServerRow } from "@/routes/cluster/health"
import { AddServer } from "@/routes/cluster/server-add"
import { ServerCards, ServerList } from "@/routes/cluster/server-card"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Tabs, TabsList, TabsTrigger } from "@zeabur-oss/design-system/components/tabs"

type NodeView = Schemas.NodeView

const asList = remembered("zeabur.servers.list", false)

/** Above this many servers the list gets a filter, a sort and a bound. */
const LIST_AT = 7
const ROWS_SHOWN = 20

export function ServersSection() {
  const t = useT()
  const nodes = useQuery(nodesQuery)
  const several = nodes.data && nodes.data.items.length > 1 ? nodes.data : undefined
  return (
    <Group
      wrap
      id="cluster-nodes"
      title={t("cluster.nodes")}
      count={several && <Together data={several} />}
      action={
        nodes.data && (
          <div className="flex items-center gap-2">
            {several ? <ViewSwitch /> : null}
            <AddServer nodes={nodes.data.items} />
          </div>
        )
      }
    >
      {nodes.isPending ? (
        <LoadingRows label={t("common.loading")} rows={2} />
      ) : isUnread(nodes) ? (
        <NotListed framed error={nodes.error} what={t("cluster.whatNodes")} resource="nodes" />
      ) : (
        <Servers data={nodes.data} />
      )}
    </Group>
  )
}

/** How many servers there are, and how much of their memory is in use. */
function Together({ data: { items, totals } }: { data: Schemas.NodeList }) {
  const t = useT()
  const { memoryPair } = useQuantityFormat()
  const used = memoryOf(totals.usage)
  const whole = memoryOf(totals.capacity)
  const count = t("cluster.serverCount", items.length)
  return used === undefined || !whole
    ? count
    : [count, t("cluster.memoryUsed", ...memoryPair(used, whole))].join(t("common.sep"))
}

function ViewSwitch() {
  const t = useT()
  const list = asList.useValue()
  return (
    <Tabs value={list ? "list" : "cards"} onValueChange={(v) => asList.set(v === "list")}>
      <TabsList aria-label={t("cluster.serversView")}>
        <TabsTrigger value="cards" aria-label={t("cluster.viewCards")}>
          <SquaresFourIcon aria-hidden="true" />
        </TabsTrigger>
        <TabsTrigger value="list" aria-label={t("cluster.viewList")}>
          <ListBulletsIcon aria-hidden="true" />
        </TabsTrigger>
      </TabsList>
    </Tabs>
  )
}

type Sort = "worst" | "name" | "memory" | "disk"

const sorters = (
  worstFirst: readonly string[],
): Record<Sort, (a: NodeView, b: NodeView) => number> => ({
  worst: (a, b) => worstFirst.indexOf(a.name) - worstFirst.indexOf(b.name),
  name: (a, b) => a.name.localeCompare(b.name),
  memory: (a, b) => (memoryUsed(b) ?? -1) - (memoryUsed(a) ?? -1) || a.name.localeCompare(b.name),
  disk: (a, b) =>
    (diskShare(b.disk) ?? -1) - (diskShare(a.disk) ?? -1) || a.name.localeCompare(b.name),
})

function Servers({ data }: { data: Schemas.NodeList }) {
  const t = useT()
  const nodes = data.items
  return (
    <div className="divide-y divide-v2-border">
      {nodes.length > LIST_AT ? <ManyServers data={data} /> : <Shown nodes={nodes} />}
      {nodes.length === 1 ? (
        <p className="px-5 py-3 type-meta text-secondary">{t("cluster.oneServer")}</p>
      ) : null}
      <Notes data={data} framed />
      <ApiServerRow />
    </div>
  )
}

function Shown({ nodes }: { nodes: readonly NodeView[] }) {
  const list = asList.useValue()
  const skew = useQuery(upgradesQuery).data?.skew ?? []
  const View = list && nodes.length > 1 ? ServerList : ServerCards
  return <View nodes={nodes} skew={skew} />
}

function ManyServers({ data }: { data: Schemas.NodeList }) {
  const t = useT()
  const [query, setQuery] = useState("")
  const [sort, setSort] = useState<Sort>("worst")
  const [all, setAll] = useState(false)
  const needle = query.trim().toLowerCase()
  const found = data.items
    .filter((node) => [node.name, ...node.roles].some((s) => s.toLowerCase().includes(needle)))
    .toSorted(sorters(data.worstFirst)[sort])
  return (
    <>
      <NodeFilters query={query} onQuery={setQuery} sort={sort} onSort={setSort} />
      {found.length === 0 ? (
        <NothingFound
          framed
          title={t("cluster.noNodeMatch", query.trim())}
          onClear={() => setQuery("")}
        />
      ) : (
        <Shown nodes={all ? found : found.slice(0, ROWS_SHOWN)} />
      )}
      {found.length > ROWS_SHOWN ? (
        <div className="px-3 py-1">
          <Button variant="ghost" size="sm" onClick={() => setAll(!all)} aria-expanded={all}>
            <CaretDownIcon aria-hidden="true" data-icon="inline-start" />
            {all ? t("cluster.fewer") : t("cluster.more", found.length - ROWS_SHOWN)}
          </Button>
        </div>
      ) : null}
    </>
  )
}

function NodeFilters({
  query,
  onQuery,
  sort,
  onSort,
}: {
  query: string
  onQuery: (query: string) => void
  sort: Sort
  onSort: (sort: Sort) => void
}) {
  const t = useT()
  return (
    <div className="flex flex-wrap items-center gap-2 px-5 py-3">
      <Segmented
        label={t("cluster.sortNodes")}
        value={sort}
        onChange={onSort}
        options={[
          { value: "worst", label: t("cluster.sortWorst") },
          { value: "name", label: t("cluster.sortName") },
          { value: "memory", label: t("cluster.memory") },
          { value: "disk", label: t("cluster.disk") },
        ]}
      />
      <FilterField value={query} onChange={onQuery} label={t("cluster.filterNodes")} />
    </div>
  )
}

/** Why the disks do not show; nothing when they do. */
function diskNote(t: Translate, data: Schemas.NodeList) {
  const disk = providerState(data.diskError)
  if (disk !== "installed") return t(`cluster.diskState.${disk}`)
  return data.items.some((node) => node.disk) ? undefined : t("cluster.diskState.not-collected")
}

/** Why some figures do not show. */
export function Notes({ data, framed }: { data: Schemas.NodeList; framed?: boolean }) {
  const t = useT()
  const usage = providerState(data.usageError)
  const lines = [
    usage === "not-installed" && t("cluster.noMetrics"),
    usage === "failed" && t("cluster.metricsUnavailable"),
    diskNote(t, data),
    data.podScan === "partial" && t("cluster.partialPods", data.podsScanned),
  ].filter((line) => typeof line === "string")
  const podsRefused = data.podScan === "unreadable"
  const metricsRefused = usage === "refused"
  return (
    <>
      {lines.length > 0 ? (
        <ul className={cn("flex flex-col gap-1 type-meta text-secondary", framed && "px-5 py-3")}>
          {lines.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      ) : null}
      {podsRefused || metricsRefused ? (
        <Forbidden
          framed={framed}
          what={podsRefused ? t("cluster.whatRequests") : t("cluster.whatUsage")}
          missing={[
            ...(podsRefused ? [{ group: "", resources: ["pods"], verbs: ["list"] }] : []),
            ...(metricsRefused
              ? [{ group: "metrics.k8s.io", resources: ["nodes"], verbs: ["list"] }]
              : []),
          ]}
          role="overview"
        />
      ) : null}
    </>
  )
}
