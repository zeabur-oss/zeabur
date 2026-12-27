import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"

import { unreadWhy, type Schemas, shownData } from "@/api/client"
import { releasesQuery, serviceTimelineQuery } from "@/api/queries"
import { Ago } from "@/components/bits"
import { EmptyLine } from "@/components/empty-page"
import { Explain } from "@/components/explain"
import { FoldedRows } from "@/components/folded"
import { GateTip, useHereGate } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { RefusedSome, Unusable } from "@/components/refused"
import { useT } from "@/i18n"
import { mergeErrors } from "@/lib/status"
import { SourceRow } from "@/routes/service/choose-source"
import { buildChoices, runsOf, type BuildRun } from "@/model/builds"
import { releasesOf } from "@/model/changes"
import { historyOf, type BuildOf, type HistoryRow } from "@/model/deployments"
import { imageParts, isTask, type Health, type Service } from "@/model/service"
import { writerOf } from "@/routes/project/side"
import type { ServicePlace } from "@/routes/search"
import { phaseWord, RunRecord, RunRevision, useRunFacts } from "@/routes/service/build-run"
import { SourceSection, useServiceBuilds } from "@/routes/service/builds"
import { Row } from "@/routes/service/deployment-row"
import { Comparison } from "@/routes/service/release-comparison"
import { useReleaseWords } from "@/routes/service/release-words"

import { Button } from "@zeabur-oss/design-system/components/button"
import { Card, CardBody } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

type Release = Schemas.WorkloadRelease
type ReleaseEntry = Extract<HistoryRow, { kind: "release" }>

const SHOWN = 10

/** What runs and what is on its way, what the service is built from, and what came before. */
export function DeploymentsTab({
  project,
  service,
  onTab,
}: {
  project: string
  service: Service
  onTab: (place: ServicePlace) => void
}) {
  const t = useT()
  const releases = useQuery(releasesQuery(project, service.kind, service.name))
  const timeline = useQuery(serviceTimelineQuery(project, service.kind, service.name))
  const { builds, built } = useServiceBuilds(project, service)
  const planner = usePlanner(project)

  if (releases.isPending || timeline.isPending)
    return <LoadingRows label={t("common.loading")} rows={4} />
  const items = shownData(releases)?.items ?? []
  const { runs } = builds
  const { now, earlier } = historyOf(
    releasesOf(items, shownData(timeline)?.items),
    builds.candidates,
    runs,
    shownData(releases)?.repositories ?? {},
    built.map(({ build }) => build.name),
  )
  const current = items.find((r) => r.current)
  const rollBack = ({ revision }: Release) =>
    void planner.plan({
      title: t("title.rollback", service.name, revision),
      changes: [{ op: "rollback", workload: { kind: service.kind, name: service.name }, revision }],
    })
  const rows = [...now, ...earlier]

  return (
    <div className="flex flex-col gap-5">
      {buildChoices(service)
        .filter((c) => !c.build)
        .map((choice) => (
          <Card key={choice.container}>
            <SourceRow project={project} service={service} choice={choice} />
          </Card>
        ))}
      {built.map((b) => (
        <SourceSection
          key={`${b.container}/${b.build.name}`}
          project={project}
          service={service}
          built={b}
          runs={runs}
          several={service.containers.length > 1}
          onTab={onTab}
        />
      ))}
      <Section id="deployments" title={t("deployments.title")}>
        <Card>
          {timeline.data?.truncated ? (
            <CardBody>
              <p className="type-meta text-secondary">{t("timeline.truncated")}</p>
            </CardBody>
          ) : null}
          <NoReleases
            error={unreadWhy(releases)}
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
        </Card>
      </Section>
      <UnreadHistory
        error={builds.error ?? unreadWhy(timeline)}
        errors={mergeErrors(builds.errors, historyErrors(timeline.data?.errors))}
      />
      {planner.dialog}
    </div>
  )
}

/** The timeline reads events too, which are not in this list. */
const historyErrors = (errors: Schemas.Status[] = []) =>
  errors.filter((error) => error.details?.kind !== "events")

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
      <CardBody>
        <Problem error={error} />
      </CardBody>
    )
  if (!empty) return null
  return <EmptyLine>{t(isTask(kind) ? "releases.noneTask" : "releases.none")}</EmptyLine>
}

const rowKey = (entry: HistoryRow) =>
  entry.kind === "build" ? `build/${entry.run.name}` : `release/${entry.row.release.name}`

const isNewest = (runs: readonly BuildRun[], { build, run }: BuildOf) =>
  runsOf(runs, build)[0]?.name === run.name

/** A build that made no release: under way, failed, cancelled, or not deployed. */
function BuildRow({ project, made, newest }: { project: string; made: BuildOf; newest: boolean }) {
  const t = useT()
  const { run, build } = made
  const at = run.startedAt ?? run.createdAt
  return (
    <Row
      listItem
      health={run.health}
      title={
        <>
          {phaseWord(t, run)}
          <RunRevision run={run} />
        </>
      }
      facts={[at ? <Ago key="at" iso={at} /> : null, ...useRunFacts(run)]}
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
  entry: ReleaseEntry
  /** The running release to compare with. Unknown while a rollback moves its number. */
  current?: Release
  managed?: string | null
  onRollback: (release: Release) => void
}) {
  const t = useT()
  const [compared, setCompared] = useState(false)
  const { release } = entry.row
  return (
    <Row
      listItem
      health={release.current ? podsHealth(release) : "idle"}
      title={<ReleaseTitle release={release} />}
      facts={useReleaseFacts(entry)}
      aside={<Versions release={release} />}
      actions={
        release.current ? undefined : (
          <>
            {current ? (
              <Button
                variant="ghost"
                aria-expanded={compared}
                onClick={() => setCompared(!compared)}
              >
                {t("releases.compare")}
              </Button>
            ) : null}
            <RollbackButton managed={managed} onClick={() => onRollback(release)} />
          </>
        )
      }
    >
      {entry.builds.map(({ run, build }) => (
        <ReleaseBuild key={run.name} project={project} run={run} build={build} />
      ))}
      {compared && current && !release.current ? (
        <Comparison release={release} current={current} />
      ) : null}
    </Row>
  )
}

const isSettled = ({ current, pods }: Release) =>
  pods.total === 0 || (current && pods.ready === pods.total)

/** When it went out, whether it is the one in use, how many of its replicas are ready while some
 * are not, and who changed it and why when the cluster says so. */
function useReleaseFacts({ at, row }: ReleaseEntry): ReactNode[] {
  const t = useT()
  const { release, entry } = row
  const who = writerOf(t, entry?.writer)
  return [
    at ? (
      <span key="at">
        {release.earlierRevisions?.length ? `${t("deployments.firstUsed")} ` : null}
        <Ago iso={at} />
      </span>
    ) : null,
    release.current ? t("releases.current") : null,
    isSettled(release) ? null : t("pod.readyCount", release.pods.ready, release.pods.total),
    who ? t("timeline.by", who) : null,
    release.changeCause,
  ]
}

/** The build a release came from. */
function ReleaseBuild({ project, run, build }: BuildOf & { project: string }) {
  const t = useT()
  return (
    <div className="flex min-w-0 flex-col">
      <span className="flex flex-wrap items-baseline gap-x-2 text-xs text-secondary">
        {phaseWord(t, run)}
        <RunRevision run={run} />
        {useRunFacts(run).join(t("common.sep"))}
      </span>
      <RunRecord project={project} run={run} build={build} newest={false} />
    </div>
  )
}

const podsHealth = ({ pods }: Release): Health => (pods.ready === pods.total ? "ok" : "warn")

function ReleaseTitle({ release }: { release: Release }) {
  const t = useT()
  return (
    useReleaseWords()(release) ?? (
      <Explain means={t("deployments.unknownBody")}>{t("deployments.unknown")}</Explain>
    )
  )
}

/** The version of each image, with the image's name when there are several. */
function Versions({ release }: { release: Release }) {
  const several = release.images.length > 1
  return release.images.map((image) => {
    const { repository, tag, digest } = imageParts(image)
    const version = tag || digest?.slice(0, 12)
    return (
      <span key={image} title={image} className="ml-3 type-mono text-tertiary" translate="no">
        {several || !version
          ? [repository.split("/").at(-1), version].filter(Boolean).join(":")
          : version}
      </span>
    )
  })
}

function RollbackButton({ managed, onClick }: { managed?: string | null; onClick: () => void }) {
  const t = useT()
  const gate = useHereGate("changeServices")
  const button = (
    <Button
      variant="ghost"
      className="-me-3"
      disabled={!!managed}
      aria-label={t("deployments.rollbackTo")}
      onClick={onClick}
    >
      <span className="max-sm:hidden">{t("deployments.rollbackTo")}</span>
      <span className="sm:hidden">{t("deployments.rollback")}</span>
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
