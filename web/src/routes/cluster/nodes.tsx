import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import CaretDownIcon from "~icons/ph/caret-down"

import { isStatus, isUnreachable, type Schemas } from "@/api/client"
import { nodesQuery, upgradesQuery } from "@/api/queries"
import { FilterField } from "@/components/filter-field"
import { Segmented } from "@/components/bits"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { ColumnNames, Sheet } from "@/components/section"
import { StatusDot, StatusPill } from "@/components/status"
import { NotRead } from "@/components/unreachable"
import { NodeShellPods, NodeShells } from "@/components/node-shell"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@zeabur-oss/design-system/components/popover"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useT, type Translate } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
import { cn } from "@/lib/utils"
import {
  diskShare,
  gaugeFill,
  type GaugeFill,
  MEMORY_PARTS,
  memoryParts,
  memoryPressure,
  memoryReserved,
  memoryScale,
  memoryUsed,
} from "@/model/node-health"
import { Forbidden } from "@/routes/cluster/forbidden"
import { NodeDialog, NodeMenu, type NodeOpen } from "@/routes/cluster/node-maintenance"
import { ApiServerRow } from "@/routes/cluster/health"
import { Section } from "@/routes/cluster/section"
import {
  ClusterTotals,
  figureTone,
  meterTone,
  readyNodes,
  ReserveHead,
  room,
} from "@/routes/cluster/totals"
import { Meter, MeterStack, meterPartTone } from "@zeabur-oss/design-system/components/meter"
import { memoryOf, millicoresOf, podsOf } from "@/lib/amount"
import { providerState } from "@/lib/status"

type NodeView = Schemas.NodeView

type Thresholds = Schemas.NodeThresholds
type IssueKind = Schemas.NodeIssueKind

/** Above this many nodes the list gets a filter, a sort and a bound. */
const LIST_AT = 7
const ROWS_SHOWN = 20

export function NodesSection() {
  const t = useT()
  const nodes = useQuery(nodesQuery)
  const skew = useQuery(upgradesQuery).data?.skew ?? []
  const data = nodes.data
  return (
    <Section
      id="cluster-nodes"
      title={t("cluster.nodes")}
      count={data ? data.items.length : undefined}
    >
      {nodes.isPending ? (
        <LoadingRows label={t("common.loading")} rows={2} />
      ) : nodes.isError ? (
        isUnreachable(nodes.error) ? (
          <NotRead />
        ) : isStatus(nodes.error, 403) ? (
          <Forbidden
            error={nodes.error}
            what={t("cluster.whatNodes")}
            missing={[{ group: "", resources: ["nodes"], verbs: ["list"] }]}
            role="overview"
          />
        ) : (
          <Problem error={nodes.error} />
        )
      ) : data ? (
        <NodeList data={data} skew={skew} />
      ) : null}
    </Section>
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

function NodeList({ data, skew }: { data: Schemas.NodeList; skew: readonly Schemas.NodeSkew[] }) {
  const t = useT()
  const nodes = data.items
  const [query, setQuery] = useState("")
  const [sort, setSort] = useState<Sort>("worst")
  const [all, setAll] = useState(false)
  const large = nodes.length > LIST_AT
  const needle = query.trim().toLowerCase()
  const sorted = nodes
    .filter((node) => [node.name, ...node.roles].some((s) => s.toLowerCase().includes(needle)))
    .toSorted(sorters(data.worstFirst)[sort])
  const shown = all ? sorted : sorted.slice(0, ROWS_SHOWN)
  return (
    <div className="flex flex-col gap-3">
      {large ? <NodeFilters query={query} onQuery={setQuery} sort={sort} onSort={setSort} /> : null}
      {sorted.length === 0 && needle ? (
        <p className="type-meta text-secondary">{t("cluster.noNodeMatch", query.trim())}</p>
      ) : (
        <NodeSheet data={data} nodes={shown} skew={skew} totals={!needle && nodes.length > 1} />
      )}
      {sorted.length > ROWS_SHOWN ? (
        <div>
          <Button variant="ghost" size="sm" onClick={() => setAll(!all)} aria-expanded={all}>
            <CaretDownIcon aria-hidden="true" data-icon="inline-start" />
            {all ? t("cluster.fewer") : t("cluster.more", sorted.length - ROWS_SHOWN)}
          </Button>
        </div>
      ) : null}
      <Notes data={data} />
    </div>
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
    <div className="flex flex-wrap items-center gap-2">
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

/** The nodes in shared columns, under what they hold together. */
function NodeSheet({
  data,
  nodes,
  skew,
  totals,
}: {
  data: Schemas.NodeList
  nodes: readonly NodeView[]
  skew: readonly Schemas.NodeSkew[]
  totals: boolean
}) {
  const t = useT()
  const disk = data.totals.disk != null || data.items.some((node) => node.disk)
  const columns = disk ? "@3xl:grid-cols-node-disk" : "@3xl:grid-cols-node"
  return (
    <div className="@container">
      <Sheet>
        <ColumnNames className={cn("hidden @3xl:grid", columns)}>
          <span>{t("cluster.nodes")}</span>
          <span>{t("cluster.cpu")}</span>
          <span>{t("cluster.memory")}</span>
          {disk ? <span>{t("cluster.disk")}</span> : null}
          <span>{t("cluster.pods")}</span>
          <span />
        </ColumnNames>
        {totals ? (
          <div className={cn("grid grid-cols-2 gap-x-6 gap-y-4 px-5 py-4", columns)}>
            <p className="text-sm font-medium text-main @max-3xl:col-span-2">
              {t("cluster.allNodes")}
              <span className="block type-meta font-normal text-secondary">
                {t("home.nodesReady", readyNodes(data.items), data.items.length)}
              </span>
            </p>
            <ClusterTotals data={data} named />
          </div>
        ) : null}
        <ul aria-label={t("cluster.nodes")} className="divide-y divide-v2-border">
          {nodes.map((node) => (
            <NodeRow
              key={node.id}
              node={node}
              skew={skew.find((s) => s.node === node.name)}
              measured={!data.usageError}
              thresholds={data.thresholds}
              columns={columns}
              disk={disk}
            />
          ))}
        </ul>
        <ApiServerRow />
      </Sheet>
    </div>
  )
}

/** Why the disks do not show; nothing when they do. */
function diskNote(t: Translate, data: Schemas.NodeList) {
  const disk = providerState(data.diskError)
  if (disk !== "installed") return t(`cluster.diskState.${disk}`)
  return data.items.some((node) => node.disk) ? undefined : t("cluster.diskState.not-collected")
}

function Notes({ data }: { data: Schemas.NodeList }) {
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
        <ul className="flex flex-col gap-1 type-meta text-secondary">
          {lines.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      ) : null}
      {podsRefused || metricsRefused ? (
        <Forbidden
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

const quiet = new Set<IssueKind>(["reservedMemory", "reservedCpu"])

/** What is wrong with a node; the reservations show in the bars. */
function NodePills({ node }: { node: NodeView }) {
  const t = useT()
  const issues = node.issues.filter((issue) => !quiet.has(issue.kind))
  const taints = node.taints.map((taint) => `${taint.key}:${taint.effect}`).join("\n")
  const pills =
    issues.length === 0 ? (
      <span className={taints ? undefined : "sr-only"}>
        {taints ? t("node.reserved") : t("status.ready")}
      </span>
    ) : (
      issues.map((issue) => (
        <StatusPill key={issue.kind} health={issue.health} size="sm">
          {issue.kind === "notReady" &&
          node.conditions.some((c) => c.type === "Ready" && c.status === "Unknown")
            ? t("status.unknown")
            : issue.kind === "draining"
              ? t("node.drainingLeft", node.movablePods ?? 0)
              : t(`node.word.${issue.kind}`)}
        </StatusPill>
      ))
    )
  return taints ? (
    <Tooltip content={<span className="whitespace-pre-line">{taints}</span>}>
      <span className="flex flex-wrap gap-1">{pills}</span>
    </Tooltip>
  ) : (
    pills
  )
}

/** The memory bar's key: the parts, which add up to the capacity, then the system reserve and what
 * pods reserve of the rest. */
function MemoryKey({ node }: { node: NodeView }) {
  const t = useT()
  const { memory } = useQuantityFormat()
  const parts = memoryParts(node)
  return (
    <div className="flex max-w-72 flex-col gap-1.5">
      {parts ? (
        <ul className="flex flex-col gap-0.5">
          {MEMORY_PARTS.map((part, i) => (
            <KeyRow key={part} swatch={meterPartTone(i)} name={t(`node.part.${part}`)}>
              {memory(parts[i] ?? 0)}
            </KeyRow>
          ))}
        </ul>
      ) : null}
      <ul className="flex flex-col gap-0.5 border-t border-rule pt-1.5 first:border-0 first:pt-0">
        <KeyRow swatch="bg-hatch text-foreground" name={t("node.part.reserve")}>
          {memory(memoryScale(node).reserve)}
        </KeyRow>
        <ReservedLine node={node} />
      </ul>
    </div>
  )
}

function KeyRow({ swatch, name, children }: { swatch: string; name: string; children: string }) {
  return (
    <li className="flex justify-between gap-4">
      <span className="flex items-center gap-1.5">
        <span aria-hidden className={cn("size-2 shrink-0 rounded-full", swatch)} />
        {name}
      </span>
      <span className="tabular-nums">{children}</span>
    </li>
  )
}

/** What pods reserve of what is allocatable, and how much is left, or over. */
function ReservedLine({ node }: { node: NodeView }) {
  const t = useT()
  const { memory, percent } = useQuantityFormat()
  const reserved = memoryReserved(node)
  if (!reserved) return null
  const over = reserved.headroom < 0
  return (
    <li className={over ? "text-warn-strong" : "text-secondary"}>
      {t(
        "node.memory.reserved",
        memory(reserved.requests),
        memory(reserved.allocatable),
        percent(reserved.share ?? 0),
      )}
      {t("common.sep")}
      {over
        ? t("node.memory.overReserved", memory(-reserved.headroom))
        : t("node.memory.headroom", memory(reserved.headroom))}
    </li>
  )
}

/** A node's name, state, roles, versions and the notes that belong to it. */
function NodeName({ node, skew }: { node: NodeView; skew?: Schemas.NodeSkew }) {
  const t = useT()
  return (
    <div className="flex min-w-0 flex-col gap-0.5">
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
        <span className="text-sm font-medium text-main" translate="no">
          {node.name}
        </span>
        <NodePills node={node} />
      </div>
      <div className="flex flex-wrap items-center gap-x-2 type-meta text-secondary">
        <span>{node.roles.length > 0 ? node.roles.join(", ") : t("cluster.worker")}</span>
        <KubeletVersion version={node.kubeletVersion} skew={skew} />
        <Tooltip
          content={[node.osImage, node.kernelVersion, node.containerRuntime].join(t("common.sep"))}
        >
          <span translate="no">{node.architecture}</span>
        </Tooltip>
      </div>
      {node.cordoned && (node.pinnedPods ?? 0) > 0 ? (
        <p className="type-meta text-secondary">{t("node.pinnedLeft", node.pinnedPods ?? 0)}</p>
      ) : null}
      {memoryPressure(node) ? (
        <p className="type-meta text-fail-strong">{t("node.memory.pressure")}</p>
      ) : null}
    </div>
  )
}

/** The kubelet's version, coloured when the nodes' versions differ or one is unsupported. */
function KubeletVersion({ version, skew }: { version: string; skew?: Schemas.NodeSkew }) {
  const t = useT()
  const tone = skew && (skew.unsupported ? "text-fail-strong" : "text-warn-strong")
  const why = !skew
    ? t("cluster.kubelet")
    : skew.unsupported
      ? t("cluster.skewUnsupported")
      : t("cluster.skewMixed")
  return (
    <Tooltip content={why}>
      <span className={cn("type-mono", tone)} translate="no">
        {version}
      </span>
    </Tooltip>
  )
}

function NodeRow({
  node,
  skew,
  measured,
  thresholds,
  columns,
  disk,
}: {
  node: NodeView
  skew?: Schemas.NodeSkew
  /** metrics-server was read. */
  measured: boolean
  thresholds: Thresholds
  columns: string
  /** The list has a disk column. */
  disk: boolean
}) {
  const t = useT()
  const { cores, memory } = useQuantityFormat()
  const [action, setAction] = useState<NodeOpen>()
  return (
    <li id={`node-${node.name}`} className="scroll-mt-20 px-5 py-3.5">
      <div
        className={cn(
          "relative grid grid-cols-3 items-center gap-x-6 gap-y-3",
          disk && "@max-3xl:grid-cols-2",
          columns,
        )}
      >
        <div className="col-span-full flex min-w-0 gap-3 pr-36 @3xl:col-span-1 @3xl:pr-0">
          <span className="flex h-5 shrink-0 items-center">
            <StatusDot health={node.issues[0]?.health ?? "ok"} />
          </span>
          <NodeName node={node} skew={skew} />
        </div>
        <Gauge
          title={t("cluster.cpu")}
          allocatable={room(node.allocatable).cpu}
          format={(m) => t("cluster.cores", cores(m))}
          thresholds={thresholds}
          numbers={{
            requests: millicoresOf(node.requests),
            usage: millicoresOf(node.usage),
            maximum: millicoresOf(node.limits),
          }}
        />
        <MemoryGauge node={node} thresholds={thresholds} />
        {node.disk ? (
          <Gauge
            title={t("cluster.disk")}
            allocatable={node.disk.capacityBytes}
            format={memory}
            thresholds={thresholds}
            numbers={{
              usage: node.disk.capacityBytes - node.disk.availableBytes,
              limits: thresholds.disk,
            }}
          />
        ) : disk ? (
          <span className="type-meta text-secondary">—</span>
        ) : null}
        <Gauge
          title={t("pod.pods")}
          allocatable={podsOf(node.allocatable) ?? 0}
          format={String}
          thresholds={thresholds}
          numbers={{ requests: podsOf(node.requests) }}
          count
        />
        <div className="absolute top-0 -right-2 flex items-center @3xl:static @3xl:-mr-2 @3xl:justify-end">
          <NodeShells node={node.name} />
          <NodeMenu node={node} onOpen={setAction} />
        </div>
      </div>
      <NodeShellPods node={node.name} />
      <NodeDialog node={node.name} action={action} onClose={() => setAction(undefined)} />
      {measured && !node.usage ? <span className="sr-only">{t("cluster.noUsageYet")}</span> : null}
    </li>
  )
}

/** One resource of a node: its share of what is allocatable, what pods reserve, and a bar. */
function Gauge({
  title,
  allocatable,
  format,
  thresholds,
  numbers,
  count,
}: {
  title: string
  allocatable: number
  format: (n: number) => string
  thresholds: Thresholds
  numbers: {
    requests?: number
    usage?: number
    maximum?: number
    limits?: { warn: number; fail: number }
  }
  /** Show `requests/allocatable` in place of a share, as for pods. */
  count?: boolean
}) {
  const t = useT()
  const bar = gaugeFill({
    whole: allocatable,
    allocatable,
    requests: numbers.requests,
    usage: numbers.usage,
    limits: numbers.limits,
    tight: thresholds.tight,
  })
  const label = [
    title,
    numbers.usage !== undefined
      ? t("cluster.usedOf", format(numbers.usage), format(allocatable))
      : "",
    numbers.requests !== undefined
      ? t("cluster.requestedOf", format(numbers.requests), format(allocatable))
      : "",
    numbers.maximum ? t("cluster.limits", format(numbers.maximum)) : "",
  ]
    .filter(Boolean)
    .join(", ")
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <div className="flex items-baseline justify-between gap-2 type-meta">
        <span className="text-secondary @3xl:sr-only">{title}</span>
        <GaugeFigure
          bar={bar}
          tight={thresholds.tight}
          count={count ? [numbers.requests, allocatable] : undefined}
        />
      </div>
      <Meter
        size="sm"
        value={bar.lead}
        mark={bar.mark}
        tone={meterTone[bar.health]}
        label={label}
      />
    </div>
  )
}

/** A node's memory over its capacity: the parts, the system reserve at the start over the system's
 * own use, and a mark for what pods reserve after it, all on that one scale; the key opens on
 * hover or tap. */
function MemoryGauge({ node, thresholds }: { node: NodeView; thresholds: Thresholds }) {
  const t = useT()
  const { memory } = useQuantityFormat()
  const { capacity, allocatable } = memoryScale(node)
  const requests = memoryOf(node.requests)
  const usage = memoryOf(node.usage)
  const bar = gaugeFill({
    whole: capacity,
    allocatable,
    requests,
    usage,
    limits: thresholds.memory,
    tight: thresholds.tight,
  })
  const parts = memoryParts(node)
  const label = [
    t("cluster.memory"),
    usage !== undefined ? t("cluster.usedOf", memory(usage), memory(capacity)) : "",
    requests !== undefined ? t("cluster.requestedOf", memory(requests), memory(allocatable)) : "",
    ...MEMORY_PARTS.map((part, i) =>
      parts ? t(`node.memory.${part}`, memory(parts[i] ?? 0)) : "",
    ),
  ]
    .filter(Boolean)
    .join(", ")
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <div className="flex items-baseline justify-between gap-2 type-meta">
        <span className="text-secondary @3xl:sr-only">{t("cluster.memory")}</span>
        <GaugeFigure bar={bar} tight={thresholds.tight} />
      </div>
      <Popover>
        <PopoverTrigger
          openOnHover
          delay={150}
          aria-label={t("node.memory.parts")}
          className="relative block w-full cursor-help"
        >
          {parts ? (
            <MeterStack size="sm" parts={parts} label={label} />
          ) : (
            <Meter size="sm" value={bar.lead} tone={meterTone[bar.health]} label={label} />
          )}
          <ReserveHead share={bar.reserve} />
          {bar.mark ? (
            <div
              aria-hidden
              className="absolute -inset-y-px left-(--mark) w-0.5 bg-foreground"
              style={{ "--mark": `${bar.mark * 100}%` } as React.CSSProperties}
            />
          ) : null}
        </PopoverTrigger>
        <PopoverContent side="top" align="center" className="w-auto">
          <div className="px-2 py-1.5 type-meta">
            <MemoryKey node={node} />
          </div>
        </PopoverContent>
      </Popover>
    </div>
  )
}

/** The share on the right of a gauge's title, or `requests/allocatable` for a count. */
function GaugeFigure({
  bar,
  tight,
  count,
}: {
  bar: GaugeFill
  tight: number
  count?: [number | undefined, number]
}) {
  const t = useT()
  const { percent } = useQuantityFormat()
  return (
    <span className="flex items-baseline gap-2 tabular-nums">
      {bar.reserved !== undefined && bar.reserved >= tight ? (
        <span className="text-warn-strong">
          {t("cluster.reservedShare", percent(bar.reserved))}
        </span>
      ) : null}
      {count ? (
        <span>
          {count[0] ?? <span className="text-secondary">—</span>}
          <span className="text-secondary">/{count[1] || "—"}</span>
        </span>
      ) : bar.lead !== undefined ? (
        <span className={figureTone(bar.health)}>{percent(bar.lead)}</span>
      ) : (
        <span className="text-secondary">—</span>
      )}
    </span>
  )
}
