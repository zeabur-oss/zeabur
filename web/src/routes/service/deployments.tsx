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
import { refusedAmong, RefusedSome, Unusable } from "@/components/refused"
import { FoldedRows, Section } from "@/components/section"
import { StatusDot, StatusPill } from "@/components/status"
import { YamlDiff } from "@/components/yaml"
import { releasesQuery, serviceTimelineQuery } from "@/api/queries"
import { resourceOf } from "@/lib/status"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"
import { Timeline, TimelineItem } from "@zeabur-oss/design-system/components/timeline"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useSentence, useT } from "@/i18n"
import { buildsOf, runsOf, type BuildRun } from "@/model/builds"
import {
  activityOf,
  isTrouble,
  releasesOf,
  type Happening,
  type TimelineEntry,
} from "@/model/changes"
import { historyOf, type BuildOf, type HistoryRow } from "@/model/deployments"
import { activityTone, warningTone } from "@/model/severity"
import { writerOf } from "@/routes/project/side"
import type { ServicePlace } from "@/routes/search"
import { phaseWord, RunMeta, RunRecord, RunRevision } from "@/routes/service/build-run"
import { SourceSection, useServiceBuilds } from "@/routes/service/builds"
import {
  imageParts,
  isTask,
  statusOf,
  type Event,
  type Health,
  type Service,
} from "@/model/service"

type Release = Schemas.WorkloadRelease

const SHOWN = 10

/** What runs and what is on its way, what the service is built from, and what came before. */
export function DeploymentsTab({
  project,
  service,
  events,
  views,
  onTab,
}: {
  project: string
  service: Service
  events: Event[]
  /** Switches to the events. */
  views?: ReactNode
  onTab: (place: ServicePlace) => void
}) {
  const t = useT()
  const releases = useQuery(releasesQuery(project, service.kind, service.name))
  const timeline = useQuery(serviceTimelineQuery(project, service.kind, service.name))
  const { builds, built } = useServiceBuilds(project, service)
  const planner = usePlanner(project)

  if (releases.isPending || timeline.isPending)
    return <LoadingRows label={t("common.loading")} rows={4} />
  const items = releases.data?.items ?? []
  const { runs } = builds
  const { now, earlier } = historyOf(
    releasesOf(items, timeline.data?.items),
    buildsOf(service, builds.data?.builds),
    runs,
  )
  const row = (entry: HistoryRow) =>
    entry.kind === "build" ? (
      <BuildRow project={project} made={entry} newest={isNewest(runs, entry)} />
    ) : (
      <ReleaseItem
        project={project}
        entry={entry}
        current={items.find((r) => r.current) ?? items[0]}
        managed={service.provenance.tool}
        onRollback={(release) =>
          void planner.plan({
            title: t("title.rollback", service.name, release.revision),
            changes: [
              {
                op: "rollback",
                workload: { kind: service.kind, name: service.name },
                revision: release.revision,
              },
            ],
          })
        }
      />
    )

  return (
    <div className="flex flex-col gap-8">
      <Section id="now" title={t("deployments.now")} action={views}>
        {releases.isError ? (
          <div className="px-5 py-4">
            <Problem error={releases.error} />
          </div>
        ) : null}
        {!releases.isError && !builds.incomplete && now.length === 0 ? (
          <NothingYet kind={service.kind} />
        ) : null}
        <FoldedRows items={now} limit={SHOWN} keyOf={rowKey}>
          {row}
        </FoldedRows>
      </Section>
      {built.map((b) => (
        <SourceSection
          key={`${b.container}/${b.build.name}`}
          project={project}
          service={service}
          built={b}
          runs={runs}
          several={built.length > 1}
          onTab={onTab}
        />
      ))}
      <UnreadHistory
        error={builds.error ?? timeline.error}
        errors={[
          ...builds.errors,
          ...refusedAmong(timeline.data?.errors ?? [], builds.errors.map(resourceOf)),
        ]}
      />
      <Earlier rows={earlier} truncated={timeline.data?.truncated}>
        {row}
      </Earlier>
      <Activity
        activity={activityOf(events, timeline.data?.items)}
        health={statusOf(service).health}
        onEvents={() => onTab("events")}
      />
      {planner.dialog}
    </div>
  )
}

function UnreadHistory({ error, errors }: { error: unknown; errors: Schemas.Status[] }) {
  if (error) return <Problem error={error} />
  return (
    <>
      <RefusedSome errors={errors} />
      <Unusable errors={errors} />
    </>
  )
}

function NothingYet({ kind }: { kind: Service["kind"] }) {
  const t = useT()
  return (
    <p className="px-5 py-4 type-body text-secondary">
      {t(isTask(kind) ? "releases.noneTask" : "releases.none")}
    </p>
  )
}

function Earlier({
  rows,
  truncated,
  children,
}: {
  rows: HistoryRow[]
  /** The timeline does not reach back to all of them. */
  truncated?: boolean
  children: (row: HistoryRow) => ReactNode
}) {
  const t = useT()
  if (rows.length === 0) return null
  return (
    <Section
      id="earlier"
      title={t("deployments.earlier")}
      description={truncated ? t("timeline.truncated") : undefined}
    >
      <FoldedRows items={rows} limit={SHOWN} keyOf={rowKey}>
        {children}
      </FoldedRows>
    </Section>
  )
}

const rowKey = (entry: HistoryRow) =>
  entry.kind === "build" ? `build/${entry.run.name}` : `release/${entry.row.release.name}`

const isNewest = (runs: readonly BuildRun[], { build, run }: BuildOf) =>
  runsOf(runs, build)[0]?.name === run.name

function Row({
  health,
  title,
  at,
  meta,
  actions,
  children,
}: {
  health: Health
  title: ReactNode
  at?: string
  meta?: ReactNode
  actions?: ReactNode
  children?: ReactNode
}) {
  return (
    <div className="flex min-w-0 gap-3 px-5 py-3.5">
      <span className="flex h-6 shrink-0 items-center">
        <StatusDot health={health} />
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <div className="flex min-h-6 min-w-0 flex-wrap items-center gap-x-3 gap-y-1">
          <span className="flex min-w-0 flex-wrap items-center gap-2 type-body font-medium text-main">
            {title}
          </span>
          {at ? (
            <span className="type-meta text-tertiary">
              <Ago iso={at} />
            </span>
          ) : null}
          {actions ? <span className="ml-auto flex items-center gap-1">{actions}</span> : null}
        </div>
        {meta ? <span className="type-meta text-secondary empty:hidden">{meta}</span> : null}
        {children}
      </div>
    </div>
  )
}

/** A build that made no release: under way, failed, cancelled, or not deployed. */
function BuildRow({ project, made, newest }: { project: string; made: BuildOf; newest: boolean }) {
  const t = useT()
  const { run, build } = made
  return (
    <Row
      health={run.health}
      title={
        <>
          {phaseWord(t, run)}
          <RunRevision run={run} />
        </>
      }
      at={run.startedAt ?? run.createdAt ?? undefined}
      meta={<RunMeta run={run} />}
    >
      <RunRecord project={project} run={run} build={build} newest={newest} />
    </Row>
  )
}

function ReleaseItem({
  project,
  entry,
  current,
  managed,
  onRollback,
}: {
  project: string
  entry: Extract<HistoryRow, { kind: "release" }>
  /** The release to compare with. */
  current?: Release
  managed?: string | null
  onRollback: (release: Release) => void
}) {
  const t = useT()
  const [compared, setCompared] = useState(false)
  const { release, entry: said } = entry.row
  const who = writerOf(t, said?.writer)
  return (
    <Row
      health={release.current ? podsHealth(release) : "idle"}
      title={<ReleaseTitle release={release} />}
      at={entry.at}
      meta={[release.changeCause, who ? t("timeline.by", who) : undefined]
        .filter(Boolean)
        .join(t("common.sep"))}
      actions={
        release.current ? undefined : (
          <>
            <Button
              variant="ghost"
              size="xs"
              aria-pressed={compared}
              onClick={() => setCompared(!compared)}
            >
              {t("releases.compare")}
            </Button>
            <RollbackButton managed={managed} onClick={() => onRollback(release)} />
          </>
        )
      }
    >
      <Images release={release} />
      {entry.builds.map(({ run, build }) => (
        <div key={run.name} className="flex min-w-0 flex-col">
          <span className="flex flex-wrap items-baseline gap-x-2 type-meta text-secondary">
            {phaseWord(t, run)}
            <RunRevision run={run} />
            <RunMeta run={run} />
          </span>
          <RunRecord project={project} run={run} build={build} newest={false} />
        </div>
      ))}
      {compared && current && current !== release ? (
        <Comparison from={release} to={current} />
      ) : null}
    </Row>
  )
}

const podsHealth = ({ pods }: Release): Health => (pods.ready === pods.total ? "ok" : "warn")

/** What the cluster still holds about the service, newest first, as a count that opens. */
function Activity({
  activity,
  health,
  onEvents,
}: {
  activity: Happening[]
  /** The service's health now, which says whether waiting for a node is past its allowance. */
  health?: Health
  onEvents: () => void
}) {
  const t = useT()
  if (activity.length === 0) return null
  const troubles = activity.filter(isTrouble).length
  const others = activity.length - troubles
  return (
    <section aria-labelledby="activity-title" className="flex flex-col gap-4">
      <SectionHeader id="activity-title" title={t("changes.activity")} />
      <Collapsible>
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
            <Timeline aria-labelledby="activity-title">
              {activity.map((happening) => (
                <HappeningItem
                  key={happeningKey(happening)}
                  happening={happening}
                  health={health}
                />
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
    </section>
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
    <>
      {t("changes.release", release.revision)}
      {release.current ? <Badge variant="ok">{t("releases.current")}</Badge> : null}
      {release.pods.total > 0 ? (
        <StatusPill health={podsHealth(release)} size="sm">
          {t("pod.readyCount", release.pods.ready, release.pods.total)}
        </StatusPill>
      ) : null}
    </>
  )
}

function Images({ release }: { release: Release }) {
  return (
    <span className="flex min-w-0 flex-wrap gap-x-3 gap-y-0.5">
      {release.images.map((image) => {
        const { repository, tag, digest } = imageParts(image)
        const version = tag ? `:${tag}` : digest ? `@${digest.slice(0, 12)}` : ""
        return (
          <span key={image} title={image} className="truncate font-mono text-xs" translate="no">
            {repository}
            {version ? <span className="rounded bg-muted px-1">{version}</span> : null}
          </span>
        )
      })}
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
