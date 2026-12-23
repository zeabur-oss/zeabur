// What the cluster's nodes hold together: one bar each for CPU, memory, disk and replicas. The
// cluster page puts it over its nodes; Home shows it alone.
import { useT } from "@/i18n"
import { memoryOf, millicoresOf, podsOf } from "@/lib/amount"
import { useQuantityFormat } from "@/lib/quantity"
import { cn } from "@/lib/utils"
import type { Schemas } from "@/api/client"
import { gaugeFill, type GaugeFill } from "@/model/node-health"
import type { Health } from "@/model/service"
import { Meter } from "@zeabur-oss/design-system/components/meter"

/** What a node or the cluster can hold, 0 where the list leaves an amount out. */
export const room = (list: Schemas.ResourceList) => ({
  cpu: millicoresOf(list) ?? 0,
  memory: memoryOf(list) ?? 0,
  pods: podsOf(list) ?? 0,
})
export const meterTone = {
  ok: "ok",
  warn: "warn",
  fail: "over",
  progress: "ok",
  idle: "muted",
} as const
export const figureTone = (health: Health) =>
  health === "fail" ? "text-fail-strong" : health === "warn" ? "text-warn-strong" : undefined

function Total({
  title,
  named,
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
  /** Column names over the bars say the title on a wide page. */
  named: boolean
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
  const say = describe ?? ((r: string, a: string) => t("cluster.requestedOf", r, a))
  const bar = gaugeFill({ whole, allocatable, requests, usage, limits: thresholds, tight })
  const used = usage !== undefined ? t("cluster.usedOf", format(usage), format(whole)) : ""
  const reserved = requests !== undefined ? say(format(requests), format(allocatable)) : ""
  const label = [title, used, reserved, limits ? t("cluster.limits", format(limits)) : ""]
    .filter(Boolean)
    .join(", ")
  const caption = used || reserved || t("cluster.allocatable", format(allocatable))
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <div className="flex items-baseline justify-between gap-2">
        <span className={cn("type-meta text-secondary", named && "@3xl:sr-only")}>{title}</span>
        <TotalFigure bar={bar} />
      </div>
      <div className="relative">
        <Meter value={bar.lead} mark={bar.mark} tone={meterTone[bar.health]} label={label} />
        <ReserveHead share={bar.reserve} />
      </div>
      <TotalCaption caption={caption} bar={bar} />
    </div>
  )
}

function TotalFigure({ bar }: { bar: GaugeFill }) {
  const { percent } = useQuantityFormat()
  if (bar.lead === undefined) return null
  return <span className={cn("type-figure", figureTone(bar.health))}>{percent(bar.lead)}</span>
}

/** Under a total's bar: what is used or reserved, and the share reserved. */
function TotalCaption({ caption, bar }: { caption: string; bar: GaugeFill }) {
  const t = useT()
  const { percent } = useQuantityFormat()
  return (
    <span className="type-meta text-secondary">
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

/** The system reserve at the start of a bar over capacity, where the system's own use is drawn.
 * Nothing when there is no reserve, or when the bar is over what is allocatable. */
export function ReserveHead({ share: reserve }: { share?: number }) {
  if (!reserve || reserve <= 0) return null
  return (
    <div
      aria-hidden
      className="absolute inset-y-0 left-0 w-(--reserve) rounded-l-full bg-hatch text-foreground"
      style={{ "--reserve": `${Math.min(reserve, 1) * 100}%` } as React.CSSProperties}
    />
  )
}

export function ClusterTotals({
  data,
  named = false,
}: {
  data: Schemas.NodeList
  named?: boolean
}) {
  const t = useT()
  const { cores, memory } = useQuantityFormat()
  const { totals, thresholds } = data
  const { disk } = totals
  return (
    <>
      <Total
        title={t("cluster.cpu")}
        named={named}
        tight={thresholds.tight}
        whole={room(totals.allocatable).cpu}
        allocatable={room(totals.allocatable).cpu}
        requests={millicoresOf(totals.requests)}
        limits={millicoresOf(totals.limits)}
        usage={millicoresOf(totals.usage)}
        format={(m) => t("cluster.cores", cores(m))}
      />
      <Total
        title={t("cluster.memory")}
        named={named}
        whole={room(totals.capacity).memory}
        allocatable={room(totals.allocatable).memory}
        requests={memoryOf(totals.requests)}
        limits={memoryOf(totals.limits)}
        usage={memoryOf(totals.usage)}
        format={memory}
        thresholds={thresholds.memory}
        tight={thresholds.tight}
      />
      {disk ? (
        <Total
          title={t("cluster.disk")}
          named={named}
          whole={disk.capacityBytes}
          allocatable={disk.capacityBytes}
          usage={disk.capacityBytes - disk.availableBytes}
          format={memory}
          thresholds={thresholds.disk}
          tight={thresholds.tight}
        />
      ) : null}
      <Total
        title={t("cluster.pods")}
        named={named}
        tight={thresholds.tight}
        whole={room(totals.allocatable).pods}
        allocatable={room(totals.allocatable).pods}
        requests={podsOf(totals.requests)}
        format={String}
        describe={(placed, all) => t("cluster.podsOf", placed, all)}
      />
    </>
  )
}

export const readyNodes = (items: readonly Schemas.NodeView[]) =>
  items.filter((node) => !node.issues.some((issue) => issue.kind === "notReady")).length
