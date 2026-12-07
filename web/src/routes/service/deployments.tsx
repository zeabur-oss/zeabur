import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"
import ArrowCounterClockwiseIcon from "~icons/ph/arrow-counter-clockwise"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { Ago, More } from "@/components/bits"
import { LoadingRows } from "@/components/page"
import { GateTip, useHereGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { StatusPill } from "@/components/status"
import { YamlDiff } from "@/components/yaml"
import { releasesQuery, serviceTimelineQuery } from "@/api/queries"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"
import { Timeline, TimelineItem } from "@zeabur-oss/design-system/components/timeline"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useSentence, useT } from "@/i18n"
import { cn } from "@/lib/utils"
import {
  historyOf,
  isTrouble,
  type Happening,
  type ReleaseRow,
  type TimelineEntry,
} from "@/model/changes"
import { activityTone, warningTone } from "@/model/severity"
import { writerOf } from "@/routes/project/side"
import { imageTag, isTask, statusOf, type Event, type Health, type Service } from "@/model/service"

type Release = Schemas.WorkloadRelease

/** Row actions show on hover or focus where there is a pointer that hovers, always on touch. */
const quiet = "pointer-fine:opacity-0 pointer-fine:focus-within:opacity-100"

export function DeploymentsTab({
  project,
  service,
  events,
  onEvents,
}: {
  project: string
  service: Service
  events: Event[]
  onEvents: () => void
}) {
  const t = useT()
  const releases = useQuery(releasesQuery(project, service.kind, service.name))
  const timeline = useQuery(serviceTimelineQuery(project, service.kind, service.name))
  const planner = usePlanner(project)
  const [picked, setPicked] = useState<number>()

  if (releases.isPending || timeline.isPending)
    return <LoadingRows label={t("common.loading")} rows={4} />
  if (releases.isError) return <Problem error={releases.error} />
  const items = releases.data.items
  if (items.length === 0)
    return (
      <Empty size="sm">
        <EmptyHeader>
          <EmptyMedia>
            <Illustration kind="empty" seed="releases" />
          </EmptyMedia>
          <EmptyTitle>{t("releases.noneTitle")}</EmptyTitle>
          <EmptyDescription>
            {t(isTask(service.kind) ? "releases.noneTask" : "releases.none")}
          </EmptyDescription>
        </EmptyHeader>
      </Empty>
    )

  const rows = historyOf(items, events, timeline.data?.items)
  const current = items.find((r) => r.current) ?? items[0]
  const managed = service.provenance.tool
  const health = statusOf(service).health
  const rollback = (release: Release) =>
    planner.plan({
      title: t("title.rollback", service.name, release.revision),
      changes: [
        {
          op: "rollback",
          workload: { kind: service.kind, name: service.name },
          revision: release.revision,
        },
      ],
    })
  const compare = (release: Release) =>
    setPicked((was) => (was === release.revision ? undefined : release.revision))

  return (
    <div className="flex flex-col gap-8">
      <section aria-labelledby="changes-title" className="flex flex-col gap-4">
        <SectionHeader
          id="changes-title"
          title={t("changes.title")}
          description={current ? <Lead release={current} /> : undefined}
        />
        {timeline.data?.truncated ? (
          <p className="type-meta text-muted-foreground">{t("timeline.truncated")}</p>
        ) : null}
        <Timeline aria-labelledby="changes-title">
          {rows.map((row) => (
            <ReleaseItem
              key={row.release.name}
              row={row}
              health={health}
              selected={picked === row.release.revision}
              managed={managed}
              onCompare={compare}
              onRollback={rollback}
              onEvents={onEvents}
              diff={
                current && picked === row.release.revision && row.release !== current ? (
                  <Comparison from={row.release} to={current} />
                ) : null
              }
            />
          ))}
        </Timeline>
      </section>
      {planner.dialog}
    </div>
  )
}

function Lead({ release }: { release: Release }) {
  const t = useT()
  return (
    <>
      {t("changes.lead.current", release.revision)}
      {release.createdAt ? (
        <>
          {t("common.sep")}
          {t("changes.lead.deployed")} <Ago iso={release.createdAt} />
        </>
      ) : null}
      {release.pods.total > 0 ? (
        <>
          {t("common.sep")}
          {t("pod.readyCount", release.pods.ready, release.pods.total)}
        </>
      ) : null}
    </>
  )
}

function ReleaseItem({
  row,
  health,
  selected,
  managed,
  onCompare,
  onRollback,
  onEvents,
  diff,
}: {
  row: ReleaseRow
  /** The service's health now, which says whether waiting for a node is past its allowance. */
  health?: Health
  selected: boolean
  managed?: string | null
  onCompare: (release: Release) => void
  onRollback: (release: Release) => void
  onEvents: () => void
  diff: ReactNode
}) {
  const t = useT()
  const { release, entry } = row
  const who = writerOf(t, entry?.writer)
  const at = entry?.at ?? release.createdAt
  return (
    <TimelineItem
      tone={release.current ? "ok" : "idle"}
      time={at ? <Ago iso={at} /> : undefined}
      title={<ReleaseTitle release={release} />}
      meta={
        [release.changeCause, who ? t("timeline.by", who) : undefined]
          .filter(Boolean)
          .join(t("common.sep")) || undefined
      }
      actions={
        release.current ? undefined : (
          <ReleaseActions
            release={release}
            selected={selected}
            managed={managed}
            onCompare={onCompare}
            onRollback={onRollback}
          />
        )
      }
    >
      <Images release={release} />
      <Happened happened={row.happened} health={health} onEvents={onEvents} />
      <Unsure row={row} onEvents={onEvents} />
      {diff}
    </TimelineItem>
  )
}

/** A release a rollback brought back, at a time nothing records. */
function Unsure({ row, onEvents }: { row: ReleaseRow; onEvents: () => void }) {
  const t = useT()
  if (!row.unsure) return null
  return (
    <p className="mt-1 type-meta text-muted-foreground">
      {t("changes.unsure")} <More onClick={onEvents}>{t("changes.seeEvents")}</More>
    </p>
  )
}

/** What happened since the running release started, as a count that opens. */
function Happened({
  happened,
  health,
  onEvents,
}: {
  happened: Happening[]
  health?: Health
  onEvents: () => void
}) {
  const t = useT()
  if (happened.length === 0) return null
  const troubles = happened.filter(isTrouble).length
  const others = happened.length - troubles
  return (
    <Collapsible className="mt-1">
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {[
          troubles > 0 ? t("changes.warnings", troubles) : undefined,
          others > 0 ? t("changes.others", others) : undefined,
        ]
          .filter(Boolean)
          .join(t("common.sep"))}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className="flex flex-col gap-2 pt-3">
          <Timeline aria-label={t("changes.happened")}>
            {happened.map((happening) => (
              <HappeningItem key={happeningKey(happening)} happening={happening} health={health} />
            ))}
          </Timeline>
          {troubles > 0 ? (
            <span>
              <More onClick={onEvents}>{t("changes.seeEvents")}</More>
            </span>
          ) : null}
        </div>
      </CollapsibleContent>
    </Collapsible>
  )
}

const happeningKey = (happening: Happening) =>
  happening.kind === "warning"
    ? `warning/${happening.event.id}`
    : `${happening.entry.kind}/${happening.at}/${happening.entry.message.key}`

function HappeningItem({ happening, health }: { happening: Happening; health?: Health }) {
  const time = happening.at ? <Ago iso={happening.at} /> : undefined
  return happening.kind === "warning" ? (
    <WarningItem event={happening.event} health={health} time={time} />
  ) : (
    <ActivityItem entry={happening.entry} health={health} time={time} />
  )
}

function WarningItem({ event, health, time }: { event: Event; health?: Health; time: ReactNode }) {
  return (
    <TimelineItem
      tone={warningTone(event.warning, health)}
      time={time}
      title={
        <span translate="no">
          {event.reason}
          {event.count > 1 ? (
            <span className="ml-1.5 font-normal text-tertiary">×{event.count}</span>
          ) : null}
        </span>
      }
    >
      <span className="line-clamp-2" lang="en">
        {event.note}
      </span>
    </TimelineItem>
  )
}

function ActivityItem({
  entry,
  health,
  time,
}: {
  entry: TimelineEntry
  health?: Health
  time: ReactNode
}) {
  const t = useT()
  const write = useSentence()
  const who = writerOf(t, entry.writer)
  const params = entry.message.params ?? {}
  return (
    <TimelineItem
      tone={activityTone(entry, health)}
      time={time}
      title={
        <span>
          {write(entry.message)}
          {entry.count && entry.count > 1 && params.count === undefined ? (
            <span className="ml-1.5 font-normal text-tertiary">×{entry.count}</span>
          ) : null}
        </span>
      }
      meta={
        who
          ? t("timeline.by", who)
          : params.replica
            ? `${t("events.forPod")} ${params.replica}`
            : undefined
      }
    >
      {entry.kind === "warning" && params.note ? (
        <p className="type-meta break-words text-muted-foreground" translate="no">
          {params.note}
        </p>
      ) : undefined}
    </TimelineItem>
  )
}

function ReleaseTitle({ release }: { release: Release }) {
  const t = useT()
  return (
    <span className="flex flex-wrap items-center gap-2">
      {t("changes.release", release.revision)}
      {release.current ? <Badge variant="ok">{t("releases.current")}</Badge> : null}
      {release.pods.total > 0 ? (
        <StatusPill health={release.pods.ready === release.pods.total ? "ok" : "warn"} size="sm">
          {t("pod.readyCount", release.pods.ready, release.pods.total)}
        </StatusPill>
      ) : null}
    </span>
  )
}

function Images({ release }: { release: Release }) {
  return (
    <span className="flex min-w-0 flex-wrap gap-x-3 gap-y-0.5">
      {release.images.map((image) => (
        <span key={image} title={image} className="truncate font-mono text-xs" translate="no">
          {image.replace(/[:@][^:/@]+$/, "")}
          <span className="rounded bg-muted px-1">:{imageTag(image)}</span>
        </span>
      ))}
    </span>
  )
}

function ReleaseActions({
  release,
  selected,
  managed,
  onCompare,
  onRollback,
}: {
  release: Release
  selected: boolean
  managed?: string | null
  onCompare: (release: Release) => void
  onRollback: (release: Release) => void
}) {
  const t = useT()
  return (
    <span
      className={cn(
        "flex items-center gap-1.5",
        !selected && quiet,
        "pointer-fine:group-hover/timeline:opacity-100",
      )}
    >
      <Button variant="ghost" size="xs" aria-pressed={selected} onClick={() => onCompare(release)}>
        {t("releases.compare")}
      </Button>
      <RollbackButton managed={managed} onClick={() => onRollback(release)} />
    </span>
  )
}

function RollbackButton({ managed, onClick }: { managed?: string | null; onClick: () => void }) {
  const t = useT()
  const gate = useHereGate("changeServices")
  const button = (
    <Button variant="outline" size="xs" disabled={!!managed} onClick={onClick}>
      <ArrowCounterClockwiseIcon aria-hidden="true" data-icon="inline-start" />
      {t("releases.rollback")}
    </Button>
  )
  return managed ? (
    <Tooltip content={t("common.managedByDetail", managed)}>
      <span>{button}</span>
    </Tooltip>
  ) : (
    <GateTip gate={gate}>{button}</GateTip>
  )
}

function Comparison({ from, to }: { from: Release; to: Release }) {
  const t = useT()
  const before = from.templateYaml
  const after = to.templateYaml
  return (
    <div className="mt-2 flex flex-col gap-1.5">
      <span className="type-meta font-medium text-secondary">
        {t("releases.diff", from.revision, to.revision)}
      </span>
      {before === after ? (
        <p className="text-sm text-muted-foreground">{t("releases.same")}</p>
      ) : (
        <YamlDiff before={before} after={after} />
      )}
    </div>
  )
}
