import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"
import ArrowCounterClockwiseIcon from "~icons/ph/arrow-counter-clockwise"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { Ago } from "@/components/bits"
import { LoadingRows } from "@/components/page"
import { GateTip, useHereGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { RefusedSome, Unusable } from "@/components/refused"
import { Explain, FoldedRows, Section } from "@/components/section"
import { StatusPill } from "@/components/status"
import { releasesQuery, serviceTimelineQuery } from "@/api/queries"
import { mergeErrors } from "@/lib/status"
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
import { buildsOf, runsOf, type BuildRun, type Built } from "@/model/builds"
import {
  activityOf,
  isTrouble,
  releasesOf,
  type Happening,
  type TimelineEntry,
} from "@/model/changes"
import { historyOf, type BuildOf, type HistoryRow } from "@/model/deployments"
import { activityTone } from "@/model/severity"
import { writerOf } from "@/routes/project/side"
import type { ServicePlace } from "@/routes/search"
import { phaseWord, RunMeta, RunRecord, RunRevision } from "@/routes/service/build-run"
import { happeningKey, Row } from "@/routes/service/deployment-row"
import { Warnings } from "@/routes/service/deployment-warnings"
import { Comparison } from "@/routes/service/release-comparison"
import { SourceSection, useServiceBuilds } from "@/routes/service/builds"
import { imageParts, isTask, type Event, type Health, type Service } from "@/model/service"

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
  const current = items.find((r) => r.current) ?? items[0]
  const rollBack = ({ revision }: Release) =>
    void planner.plan({
      title: t("title.rollback", service.name, revision),
      changes: [{ op: "rollback", workload: { kind: service.kind, name: service.name }, revision }],
    })
  const rows = [...now, ...earlier]
  const activity = activityOf(events, timeline.data?.items)

  return (
    <div className="flex flex-col gap-8">
      <Sources
        project={project}
        service={service}
        built={built}
        runs={runs}
        views={views}
        onTab={onTab}
      />
      <Section
        id="deployments"
        title={t("deployments.title")}
        description={timeline.data?.truncated ? t("timeline.truncated") : undefined}
        action={built.length > 0 ? undefined : views}
      >
        <NoReleases
          error={releases.error}
          empty={!builds.incomplete && rows.length === 0}
          kind={service.kind}
        />
        <FoldedRows items={rows} limit={SHOWN} keyOf={rowKey}>
          {(entry) =>
            entry.kind === "build" ? (
              <BuildRow project={project} made={entry} newest={isNewest(runs, entry)} />
            ) : (
              <ReleaseItem
                project={project}
                entry={entry}
                current={current}
                managed={service.provenance.tool}
                onRollback={rollBack}
              />
            )
          }
        </FoldedRows>
      </Section>
      <UnreadHistory
        error={builds.error ?? timeline.error}
        errors={mergeErrors(builds.errors, timeline.data?.errors ?? [])}
      />
      <Warnings
        project={project}
        service={service}
        warnings={activity.filter(isTrouble)}
        incomplete={timeline.isError}
        onEvents={() => onTab("events")}
      />
      <OtherChanges changes={activity.filter((h) => !isTrouble(h))} />
      {planner.dialog}
    </div>
  )
}

/** What the service is built from, over its deployments, with the switch to the events. */
function Sources({
  project,
  service,
  built,
  runs,
  views,
  onTab,
}: {
  project: string
  service: Service
  built: readonly Built[]
  runs: readonly BuildRun[]
  views?: ReactNode
  onTab: (place: ServicePlace) => void
}) {
  if (built.length === 0) return null
  return (
    <>
      {views ? <div className="-mb-4 ml-auto">{views}</div> : null}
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
    </>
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

function NoReleases({
  error,
  empty,
  kind,
}: {
  error: unknown
  empty: boolean
  kind: Service["kind"]
}) {
  const t = useT()
  if (error)
    return (
      <div className="px-5 py-4">
        <Problem error={error} />
      </div>
    )
  if (!empty) return null
  return (
    <p className="px-5 py-4 type-body text-secondary">
      {t(isTask(kind) ? "releases.noneTask" : "releases.none")}
    </p>
  )
}

const rowKey = (entry: HistoryRow) =>
  entry.kind === "build" ? `build/${entry.run.name}` : `release/${entry.row.release.name}`

const isNewest = (runs: readonly BuildRun[], { build, run }: BuildOf) =>
  runsOf(runs, build)[0]?.name === run.name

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
  return (
    <Row
      health={release.current ? podsHealth(release) : "idle"}
      title={<ReleaseTitle release={release} />}
      at={entry.at}
      before={release.earlierRevisions?.length ? t("deployments.firstUsed") : undefined}
      meta={<ReleaseMeta release={release} writer={said?.writer} />}
      actions={
        release.current ? undefined : (
          <>
            <Button
              variant="ghost"
              size="xs"
              aria-expanded={compared}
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
        <Comparison release={release} current={current} />
      ) : null}
    </Row>
  )
}

/** Its number, and who changed it and why when the cluster says so. */
function ReleaseMeta({ release, writer }: { release: Release; writer?: TimelineEntry["writer"] }) {
  const t = useT()
  const who = writerOf(t, writer)
  return [
    t("changes.release", release.revision),
    release.changeCause,
    who ? t("timeline.by", who) : undefined,
  ]
    .filter(Boolean)
    .join(t("common.sep"))
}

const podsHealth = ({ pods }: Release): Health => (pods.ready === pods.total ? "ok" : "warn")

/** The writes of any tool to the service, newest first, as a count that opens. */
function OtherChanges({ changes }: { changes: Happening[] }) {
  const t = useT()
  if (changes.length === 0) return null
  return (
    <section aria-labelledby="activity-title" className="flex flex-col gap-4">
      <SectionHeader id="activity-title" title={t("changes.activity")} />
      <Collapsible>
        <CollapsibleTrigger variant="disclosure">
          <CaretRightIcon aria-hidden="true" />
          {t("changes.others", changes.length)}
        </CollapsibleTrigger>
        <CollapsibleContent>
          <div className="pt-3">
            <Timeline aria-labelledby="activity-title">
              {changes.map((change) =>
                change.kind === "timeline" ? (
                  <ActivityItem key={happeningKey(change)} entry={change.entry} />
                ) : null,
              )}
            </Timeline>
          </div>
        </CollapsibleContent>
      </Collapsible>
    </section>
  )
}

function ActivityItem({ entry }: { entry: TimelineEntry }) {
  const t = useT()
  const write = useSentence()
  const who = writerOf(t, entry.writer)
  return (
    <TimelineItem
      tone={activityTone(entry)}
      time={<Ago iso={entry.at} />}
      title={write(entry.message)}
      meta={who ? t("timeline.by", who) : undefined}
    />
  )
}

/** The changes a title names before it counts the rest. */
const NAMED = 2

function ReleaseTitle({ release }: { release: Release }) {
  const t = useT()
  const write = useSentence()
  const changed = release.changed ?? []
  const more = changed.length - NAMED
  return (
    <>
      {changed.length > 0 ? (
        <span>
          {[
            ...changed.slice(0, NAMED).map(write),
            ...(more > 0 ? [t("deployments.andMore", more)] : []),
          ].join(t("common.sep"))}
        </span>
      ) : (
        <Explain means={t("deployments.unknownBody")}>{t("deployments.unknown")}</Explain>
      )}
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
          <span
            key={image}
            title={image}
            className="truncate font-mono text-xs text-tertiary"
            translate="no"
          >
            {repository}
            {version}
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
      {t("deployments.rollbackTo")}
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
