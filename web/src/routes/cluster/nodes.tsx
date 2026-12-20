import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import CaretDownIcon from "~icons/ph/caret-down"
import MagnifyingGlassIcon from "~icons/ph/magnifying-glass"

import { isStatus, isUnreachable, type Schemas } from "@/api/client"
import { nodesQuery, upgradesQuery } from "@/api/queries"
import { Segmented } from "@/components/bits"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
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
import { useT } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
import { cn } from "@/lib/utils"
import {
  diskShare,
  fillHealth,
  MEMORY_PARTS,
  memoryParts,
  memoryPressure,
  memoryReserved,
  memoryScale,
  memoryUsed,
  share,
} from "@/model/node-health"
import type { Health } from "@/model/service"
import { useIssueText } from "@/routes/cluster/attention"
import { Forbidden } from "@/routes/cluster/forbidden"
import { NodeDialog, NodeMenu, type NodeOpen } from "@/routes/cluster/node-maintenance"
import { Section } from "@/routes/cluster/section"
import { Meter, MeterStack, meterPartTone } from "@zeabur-oss/design-system/components/meter"
import { memoryOf, millicoresOf, podsOf } from "@/lib/amount"

type NodeView = Schemas.NodeView

/** What a node or the cluster can hold, 0 where the list leaves an amount out. */
const room = (list: Schemas.ResourceList) => ({
  cpu: millicoresOf(list) ?? 0,
  memory: memoryOf(list) ?? 0,
  pods: podsOf(list) ?? 0,
})
type Thresholds = Schemas.NodeThresholds
type IssueKind = Schemas.NodeIssueKind

/** Above this many nodes the list gets a filter, a sort and a bound. */
const LIST_AT = 7
const ROWS_SHOWN = 20

const meterTone = { ok: "ok", warn: "warn", fail: "over", progress: "ok", idle: "muted" } as const
const figureTone = (health: Health) =>
  health === "fail" ? "text-fail-strong" : health === "warn" ? "text-warn-strong" : undefined

/** What leads a bar: measured use over `whole` when there is one, coloured by how full it is; else
 * what pods reserve of what is allocatable, which only says whether new pods fit. What is
 * allocatable is the end of `whole`, after the system reserve, so the mark for the requests
 * starts there. */
function fill({
  whole,
  allocatable,
  requests,
  usage,
  limits,
  tight,
}: {
  whole: number
  allocatable: number
  requests?: number
  usage?: number
  limits?: { warn: number; fail: number }
  tight: number
}) {
  const used = share(usage, whole)
  const reserved = share(requests, allocatable)
  const full = (reserved ?? 0) >= tight
  if (used !== undefined)
    return {
      lead: used,
      mark:
        requests === undefined
          ? undefined
          : Math.min(share(whole - allocatable + requests, whole) ?? 0, 1),
      reserved,
      tight: full,
      health: limits ? fillHealth(used, limits) : ("ok" as Health),
    }
  return {
    lead: reserved,
    mark: undefined,
    reserved: undefined,
    tight: full,
    health: full ? ("warn" as Health) : ("ok" as Health),
  }
}

function Total({
  title,
  whole,
  allocatable,
  requests,
  limits,
  usage,
  format,
  thresholds,
  tight,
  describe,
}: {
  title: string
  /** What use is measured against: capacity for memory, else allocatable. */
  whole: number
  allocatable: number
  requests?: number
  limits?: number
  usage?: number
  format: (value: number) => string
  thresholds?: { warn: number; fail: number }
  tight: number
  describe?: (requests: string, allocatable: string) => string
}) {
  const t = useT()
  const { percent } = useQuantityFormat()
  const say = describe ?? ((r: string, a: string) => t("cluster.requestedOf", r, a))
  const bar = fill({ whole, allocatable, requests, usage, limits: thresholds, tight })
  const used = usage !== undefined ? t("cluster.usedOf", format(usage), format(whole)) : ""
  const reserved = requests !== undefined ? say(format(requests), format(allocatable)) : ""
  const label = [title, used, reserved, limits ? t("cluster.limits", format(limits)) : ""]
    .filter(Boolean)
    .join(", ")
  const caption = used || reserved || t("cluster.allocatable", format(allocatable))
  return (
    <div className="flex min-w-0 flex-1 basis-44 flex-col gap-2">
      <div className="flex items-baseline justify-between gap-2">
        <span className="type-meta text-muted-foreground">{title}</span>
        {bar.lead !== undefined ? (
          <span className={cn("type-figure", figureTone(bar.health))}>{percent(bar.lead)}</span>
        ) : null}
      </div>
      <div className="relative">
        <Meter value={bar.lead} mark={bar.mark} tone={meterTone[bar.health]} label={label} />
        <ReserveHead whole={whole} allocatable={allocatable} />
      </div>
      <TotalCaption caption={caption} bar={bar} />
    </div>
  )
}

/** Under a total's bar: what is used or reserved, and the share reserved. */
function TotalCaption({ caption, bar }: { caption: string; bar: ReturnType<typeof fill> }) {
  const t = useT()
  const { percent } = useQuantityFormat()
  return (
    <span className="type-meta text-muted-foreground">
      {caption}
      {bar.reserved !== undefined ? (
        <>
          {t("common.sep")}
          <span className={cn(bar.tight && "text-warn-strong")}>
            {t("cluster.reservedShare", percent(bar.reserved))}
          </span>
        </>
      ) : null}
    </span>
  )
}

export function NodesSection() {
  const t = useT()
  const nodes = useQuery(nodesQuery)
  const skew = useQuery(upgradesQuery).data?.skew ?? []
  const { cores, memory } = useQuantityFormat()
  const plain = (n: number) => String(n)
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
            missing={[{ group: "", resources: ["nodes"] }]}
            role="overview"
          />
        ) : (
          <Problem error={nodes.error} />
        )
      ) : data ? (
        <div className="flex flex-col gap-5">
          <div className="flex flex-col gap-4 rounded-lg bg-plane px-4 py-4">
            <div className="flex flex-wrap gap-x-8 gap-y-5">
              <Total
                title={t("cluster.cpu")}
                tight={data.thresholds.tight}
                whole={room(data.totals.allocatable).cpu}
                allocatable={room(data.totals.allocatable).cpu}
                requests={millicoresOf(data.totals.requests)}
                limits={millicoresOf(data.totals.limits)}
                usage={millicoresOf(data.totals.usage)}
                format={(m) => t("cluster.cores", cores(m))}
              />
              <Total
                title={t("cluster.memory")}
                whole={room(data.totals.capacity).memory}
                allocatable={room(data.totals.allocatable).memory}
                requests={memoryOf(data.totals.requests)}
                limits={memoryOf(data.totals.limits)}
                usage={memoryOf(data.totals.usage)}
                format={memory}
                thresholds={data.thresholds.memory}
                tight={data.thresholds.tight}
              />
              {data.totals.disk ? (
                <Total
                  title={t("cluster.disk")}
                  whole={data.totals.disk.capacityBytes}
                  allocatable={data.totals.disk.capacityBytes}
                  usage={data.totals.disk.capacityBytes - data.totals.disk.availableBytes}
                  format={memory}
                  thresholds={data.thresholds.disk}
                  tight={data.thresholds.tight}
                />
              ) : null}
              <Total
                title={t("cluster.pods")}
                tight={data.thresholds.tight}
                whole={room(data.totals.allocatable).pods}
                allocatable={room(data.totals.allocatable).pods}
                requests={podsOf(data.totals.requests)}
                format={plain}
                describe={(placed, room) => t("cluster.podsOf", placed, room)}
              />
            </div>
            <Worst data={data} />
            <Notes data={data} />
          </div>
          <NodeList data={data} skew={skew} />
        </div>
      ) : null}
    </Section>
  )
}

/** The totals average the nodes; the one that is in trouble is named under them. */
function Worst({ data }: { data: Schemas.NodeList }) {
  const issueText = useIssueText()
  const node = data.items.find((n) => n.name === data.worst)
  const issue = node?.issues[0]
  if (!node || !issue) return null
  const { text } = issueText({
    kind: issue.kind,
    health: issue.health,
    problem: true,
    issues: [{ node: node.name, health: issue.health, share: issue.share }],
  })
  return (
    <a
      href={`#node-${node.name}`}
      className="flex items-center gap-2 border-t border-rule pt-3 type-meta hover:underline"
    >
      <StatusDot health={issue.health} />
      {text}
    </a>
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
  const matching = needle
    ? nodes.filter(
        (node) =>
          node.name.toLowerCase().includes(needle) ||
          node.roles.some((role) => role.toLowerCase().includes(needle)),
      )
    : nodes
  const sorted = matching.toSorted(sorters(data.worstFirst)[sort])
  const shown = large && !all ? sorted.slice(0, ROWS_SHOWN) : sorted
  return (
    <div className="flex flex-col gap-3">
      {large ? (
        <div className="flex flex-wrap items-center gap-2">
          <Segmented
            label={t("cluster.sortNodes")}
            value={sort}
            onChange={setSort}
            options={[
              { value: "worst", label: t("cluster.sortWorst") },
              { value: "name", label: t("cluster.sortName") },
              { value: "memory", label: t("cluster.memory") },
              { value: "disk", label: t("cluster.disk") },
            ]}
          />
          <label className="flex h-8 w-full items-center gap-2 rounded-lg border bg-background px-2.5 sm:ml-auto sm:w-64">
            <MagnifyingGlassIcon className="size-4 text-muted-foreground" aria-hidden="true" />
            <input
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              aria-label={t("cluster.filterNodes")}
              placeholder={t("cluster.filterNodes")}
              className="w-full bg-transparent text-sm outline-none placeholder:text-muted-foreground"
            />
          </label>
        </div>
      ) : null}
      {needle && matching.length === 0 ? (
        <p className="type-meta text-muted-foreground">{t("cluster.noNodeMatch", query.trim())}</p>
      ) : (
        <ul aria-label={t("cluster.nodes")} className="grid grid-cols-node-cards gap-3">
          {shown.map((node) => (
            <NodeRow
              key={node.id}
              node={node}
              skew={skew.find((s) => s.node === node.name)}
              metrics={data.metrics}
              thresholds={data.thresholds}
            />
          ))}
        </ul>
      )}
      {large && sorted.length > ROWS_SHOWN ? (
        <div>
          <Button variant="ghost" size="sm" onClick={() => setAll(!all)} aria-expanded={all}>
            <CaretDownIcon aria-hidden="true" data-icon="inline-start" />
            {all ? t("cluster.fewer") : t("cluster.more", sorted.length - ROWS_SHOWN)}
          </Button>
        </div>
      ) : null}
    </div>
  )
}

function Notes({ data }: { data: Schemas.NodeList }) {
  const t = useT()
  const lines: string[] = []
  if (data.metrics === "not-installed") lines.push(t("cluster.noMetrics"))
  if (data.metrics === "unavailable") lines.push(t("cluster.metricsUnavailable"))
  if (data.disk !== "available") lines.push(t(`cluster.diskState.${data.disk}`))
  if (data.podScan === "partial") lines.push(t("cluster.partialPods", data.podsScanned))
  if (data.unscheduledPods > 0) lines.push(t("cluster.unscheduled", data.unscheduledPods))
  const podsRefused = data.podScan === "unreadable"
  const metricsRefused = data.metrics === "unreadable"
  return (
    <>
      {lines.length > 0 ? (
        <ul className="flex flex-col gap-1 type-meta text-muted-foreground">
          {lines.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      ) : null}
      {podsRefused || metricsRefused ? (
        <Forbidden
          what={podsRefused ? t("cluster.whatRequests") : t("cluster.whatUsage")}
          missing={[
            ...(podsRefused ? [{ group: "", resources: ["pods"] }] : []),
            ...(metricsRefused ? [{ group: "metrics.k8s.io", resources: ["nodes"] }] : []),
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
      <StatusPill health="ok" size="sm">
        {t("status.ready")}
      </StatusPill>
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
    <li className={over ? "text-warn-strong" : "text-muted-foreground"}>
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

/** The system reserve at the start of a bar over capacity, where the system's own use is drawn.
 * Nothing when there is no reserve. */
function ReserveHead({ whole, allocatable }: { whole: number; allocatable: number }) {
  const reserve = share(whole - allocatable, whole)
  if (!reserve || reserve <= 0) return null
  return (
    <div
      aria-hidden
      className="absolute inset-y-0 left-0 w-(--reserve) rounded-l-full bg-hatch text-foreground"
      style={{ "--reserve": `${Math.min(reserve, 1) * 100}%` } as React.CSSProperties}
    />
  )
}

/** A node's name, state, roles, versions and the notes that belong to it. */
function NodeName({ node, skew }: { node: NodeView; skew?: Schemas.NodeSkew }) {
  const t = useT()
  return (
    <div className="flex min-w-0 flex-col gap-0.5">
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
        <span className="font-semibold" translate="no">
          {node.name}
        </span>
        <NodePills node={node} />
      </div>
      <div className="flex flex-wrap items-center gap-x-2 type-meta text-muted-foreground">
        <span>{node.roles.length > 0 ? node.roles.join(", ") : t("cluster.worker")}</span>
        <KubeletVersion version={node.kubeletVersion} skew={skew} />
        <Tooltip
          content={[node.osImage, node.kernelVersion, node.containerRuntime].join(t("common.sep"))}
        >
          <span translate="no">{node.architecture}</span>
        </Tooltip>
      </div>
      {node.cordoned && (node.pinnedPods ?? 0) > 0 ? (
        <p className="type-meta text-muted-foreground">
          {t("node.pinnedLeft", node.pinnedPods ?? 0)}
        </p>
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
  metrics,
  thresholds,
}: {
  node: NodeView
  skew?: Schemas.NodeSkew
  metrics: Schemas.MetricsState
  thresholds: Thresholds
}) {
  const t = useT()
  const { cores, memory } = useQuantityFormat()
  const [action, setAction] = useState<NodeOpen>()
  return (
    <li
      id={`node-${node.name}`}
      className="@container flex scroll-mt-20 flex-col gap-3 rounded-lg border border-rule p-4"
    >
      <div className="flex items-start justify-between gap-2">
        <NodeName node={node} skew={skew} />
        <div className="-my-1 flex shrink-0 items-center">
          <NodeShells node={node.name} />
          <NodeMenu node={node} onOpen={setAction} />
        </div>
      </div>
      <div className="grid gap-x-8 gap-y-2.5 @2xl:grid-cols-4">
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
        ) : null}
        <Gauge
          title={t("pod.pods")}
          allocatable={podsOf(node.allocatable) ?? 0}
          format={(n) => String(n)}
          thresholds={thresholds}
          numbers={{ requests: podsOf(node.requests) }}
          count
        />
      </div>
      <NodeShellPods node={node.name} />
      <NodeDialog node={node.name} action={action} onClose={() => setAction(undefined)} />
      {metrics === "available" && !node.usage ? (
        <span className="sr-only">{t("cluster.noUsageYet")}</span>
      ) : null}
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
  const bar = fill({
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
        <span className="text-muted-foreground">{title}</span>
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
  const bar = fill({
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
        <span className="text-muted-foreground">{t("cluster.memory")}</span>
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
          <ReserveHead whole={capacity} allocatable={allocatable} />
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
  bar: ReturnType<typeof fill>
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
          {count[0] ?? <span className="text-muted-foreground">—</span>}
          <span className="text-muted-foreground">/{count[1] || "—"}</span>
        </span>
      ) : bar.lead !== undefined ? (
        <span className={figureTone(bar.health)}>{percent(bar.lead)}</span>
      ) : (
        <span className="text-muted-foreground">—</span>
      )}
    </span>
  )
}
