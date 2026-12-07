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
import { NodeShells } from "@/components/node-shell"
import { Button } from "@zeabur-oss/design-system/components/button"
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

/** What leads a bar: measured use when there is one, coloured by how full it is; else what pods
 * reserve, which only says whether new pods fit. */
function fill({
  allocatable,
  requests,
  usage,
  limits,
  tight,
}: {
  allocatable: number
  requests?: number
  usage?: number
  limits?: { warn: number; fail: number }
  tight: number
}) {
  const used = share(usage, allocatable)
  const reserved = share(requests, allocatable)
  const full = (reserved ?? 0) >= tight
  if (used !== undefined)
    return {
      lead: used,
      mark: reserved,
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
  const bar = fill({ allocatable, requests, usage, limits: thresholds, tight })
  const used = usage !== undefined ? t("cluster.usedOf", format(usage), format(allocatable)) : ""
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
      <Meter value={bar.lead} mark={bar.mark} tone={meterTone[bar.health]} label={label} />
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
    </div>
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
                allocatable={room(data.totals.allocatable).cpu}
                requests={millicoresOf(data.totals.requests)}
                limits={millicoresOf(data.totals.limits)}
                usage={millicoresOf(data.totals.usage)}
                format={(m) => t("cluster.cores", cores(m))}
              />
              <Total
                title={t("cluster.memory")}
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
                allocatable={room(data.totals.allocatable).pods}
                requests={podsOf(data.totals.requests)}
                format={plain}
                describe={(placed, room) => t("cluster.podsOf", placed, room)}
              />
            </div>
            <Worst data={data} />
          </div>
          <Notes data={data} />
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
        <div className="flex flex-col gap-2">
          <NodeHeader />
          <ul aria-label={t("cluster.nodes")} className="flex flex-col">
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
        </div>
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

/** The columns of the node table; under `md` a node stacks into two columns. */
const COLUMNS = "grid grid-cols-2 items-center gap-x-6 gap-y-2 md:grid-cols-nodes"

function MemoryLegend() {
  const t = useT()
  return (
    <ul className="flex flex-wrap gap-x-2.5 gap-y-1">
      {MEMORY_PARTS.map((part, i) => (
        <li key={part} className="flex items-center gap-1">
          <span aria-hidden className={cn("size-2 shrink-0 rounded-full", meterPartTone(i))} />
          {t(`node.part.${part}`)}
        </li>
      ))}
    </ul>
  )
}

function NodeHeader() {
  const t = useT()
  return (
    <>
      <div className="flex flex-wrap items-center gap-x-3 type-meta text-muted-foreground md:hidden">
        <span>{t("cluster.memory")}</span>
        <MemoryLegend />
      </div>
      <div
        aria-hidden
        className={cn(COLUMNS, "hidden pb-2 type-meta text-muted-foreground md:grid")}
      >
        <span>{t("cluster.nodes")}</span>
        <span>{t("cluster.cpu")}</span>
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
          <span>{t("cluster.memory")}</span>
          <MemoryLegend />
        </div>
        <span>{t("cluster.disk")}</span>
        <span>{t("pod.pods")}</span>
        <span />
      </div>
    </>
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
    <li id={`node-${node.name}`} className={cn(COLUMNS, "scroll-mt-20 border-t border-rule py-3")}>
      <div className="col-start-1 row-start-1 flex min-w-0 flex-col gap-0.5 md:col-auto md:row-auto">
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <span className="font-semibold" translate="no">
            {node.name}
          </span>
          <NodePills node={node} />
        </div>
        <div className="flex flex-wrap items-center gap-x-2 type-meta text-muted-foreground">
          <span>{node.roles.length > 0 ? node.roles.join(", ") : t("cluster.worker")}</span>
          <Tooltip
            content={
              skew
                ? skew.unsupported
                  ? t("cluster.skewUnsupported")
                  : t("cluster.skewMixed")
                : t("cluster.kubelet")
            }
          >
            <span
              className={cn(
                "type-mono",
                skew && (skew.unsupported ? "text-fail-strong" : "text-warn-strong"),
              )}
              translate="no"
            >
              {node.kubeletVersion}
            </span>
          </Tooltip>
          <Tooltip
            content={[node.osImage, node.kernelVersion, node.containerRuntime].join(
              t("common.sep"),
            )}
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
      <Gauge
        title={t("cluster.memory")}
        allocatable={room(node.allocatable).memory}
        format={memory}
        thresholds={thresholds}
        numbers={{
          requests: memoryOf(node.requests),
          usage: memoryOf(node.usage),
          maximum: memoryOf(node.limits),
          limits: thresholds.memory,
        }}
        parts={memoryParts(node)}
      />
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
      ) : (
        <span aria-hidden className="hidden type-meta text-muted-foreground md:block">
          —
        </span>
      )}
      <span className="type-meta tabular-nums">
        <span className="text-muted-foreground md:hidden">{t("pod.pods")} </span>
        {podsOf(node.requests) ?? <span className="text-muted-foreground">—</span>}
        <span className="text-muted-foreground">/{podsOf(node.allocatable) ?? "—"}</span>
      </span>
      <div className="col-start-2 row-start-1 flex items-center justify-self-end md:col-auto md:row-auto">
        <NodeShells node={node.name} />
        <NodeMenu node={node} onOpen={setAction} />
      </div>
      <NodeDialog node={node.name} action={action} onClose={() => setAction(undefined)} />
      {metrics === "available" && !node.usage ? (
        <span className="sr-only">{t("cluster.noUsageYet")}</span>
      ) : null}
    </li>
  )
}

/** One resource of a node: its share, what pods reserve, and a bar. Memory with `parts` draws
 * the system, Zeabur's components, the services and what is free, all over what is allocatable,
 * so the bar fills as far as the share says. */
function Gauge({
  title,
  allocatable,
  format,
  thresholds,
  numbers,
  parts,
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
  parts?: number[]
}) {
  const t = useT()
  const { memory, percent } = useQuantityFormat()
  const bar = fill({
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
  const said = parts
    ? MEMORY_PARTS.map((part, i) => t(`node.memory.${part}`, memory(parts[i] ?? 0)))
    : undefined
  const used = parts ? parts.slice(0, 3).reduce((sum, part) => sum + part, 0) : 0
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <div className="flex items-baseline justify-between gap-2 type-meta">
        <span className={figureTone(bar.health)}>
          <span className="text-muted-foreground md:hidden">{title} </span>
          {bar.lead !== undefined ? (
            percent(bar.lead)
          ) : (
            <span className="text-muted-foreground">—</span>
          )}
        </span>
        {bar.reserved !== undefined ? (
          <span
            className={cn(
              "text-muted-foreground",
              bar.reserved >= thresholds.tight && "text-warn-strong",
            )}
          >
            {t("cluster.reservedShare", percent(bar.reserved))}
          </span>
        ) : null}
      </div>
      {parts && said ? (
        <Tooltip content={<span className="whitespace-pre-line">{said.join("\n")}</span>}>
          <div className="relative">
            <MeterStack
              size="sm"
              parts={[...parts.slice(0, 3), Math.max(allocatable - used, 0)]}
              label={[label, ...said].join(t("common.sep"))}
            />
            {bar.mark ? (
              <div
                aria-hidden
                className="absolute -inset-y-px left-(--mark) w-0.5 bg-foreground"
                style={{ "--mark": `${Math.min(bar.mark, 1) * 100}%` } as React.CSSProperties}
              />
            ) : null}
          </div>
        </Tooltip>
      ) : (
        <Meter
          size="sm"
          value={bar.lead}
          mark={bar.mark}
          tone={meterTone[bar.health]}
          label={label}
        />
      )}
    </div>
  )
}
