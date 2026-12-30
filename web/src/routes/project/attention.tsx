// Needs attention: what services did, the server's list of what is wrong, the failing backups, and the
// suggestions.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"

import { reading, type Schemas } from "@/api/client"
import {
  databaseBackupsQuery,
  projectGapsQuery,
  projectProblemsQuery,
  projectQuery,
} from "@/api/queries"
import { failingCoverage, lastOf, useBackups, type Coverage } from "@/components/backups"
import { useVerdicts } from "@/components/browser-check"
import { ClusterProblem, ProblemsUnchecked } from "@/components/cluster-problem"
import { useDatabases } from "@/components/databases"
import { GapRow, useRowText } from "@/components/gaps"
import { useGate } from "@/components/gate"
import { UnreadKinds } from "@/components/refused"
import { Section } from "@/components/section"
import { useI18n, useT } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { PHONE, useMedia } from "@/lib/media"
import { useOutside } from "@/lib/project-name"
import { unanswered } from "@/model/databases"
import { partial } from "@/model/problems"
import { outages, unlisted, type DatabaseRow, type DiskRow } from "@/model/project-backups"
import type { Project, Service } from "@/model/service"
import { isBroken, open, rowsOf, suggestionsOf, type SuggestionRow } from "@/model/suggestions"
import { AttentionRow } from "@/components/attention-row"
import { ProblemGroupRow } from "@/routes/project/problem-group"
import { SuspectRow, useSuspects } from "@/routes/project/suspects"
import { useBackupRows } from "@/routes/project/use-backup-rows"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

/** Problems the list shows before "Show all". */
const PROBLEMS_SHOWN = 5
const PROBLEMS_SHOWN_PHONE = 3

interface BackupLine {
  key: string
  title: string
  detail: string
}

interface Backups {
  backups: BackupLine[]
}

interface Props {
  project: string
  data: Project
  unreadable: Schemas.Status[]
  /** Puts it in a page column of its own, above the map. */
  className?: string
}

export function NeedsAttention(props: Props) {
  const backups = reading(useBackups(props.project))
  const listed = useDatabases(props.project).data
  // Only the backups are read apart, when there is a database that can have some.
  const databases = reading(
    useQuery({
      ...databaseBackupsQuery(props.project),
      enabled: !!listed?.items.some((database) => !database.unmanaged),
    }),
  )
  const failing =
    (backups.state === "known" && failingCoverage(backups.data.coverage).length > 0) ||
    (databases.state === "known" &&
      databases.data.items.some(({ backups: { standing } }) =>
        ["failing", "stalled"].includes(standing.state),
      ))
  const t = useT()
  const unread = [
    backups.state === "failed" ? t("cluster.backups") : "",
    // The line at the services says it of an operator that does not answer.
    databases.state === "failed" && unanswered(listed).length === 0
      ? t("projectSettings.unreadDatabases")
      : "",
  ].filter(Boolean)
  // The disks behind the backups are read only when a backup fails.
  return failing ? (
    <WithBackups {...props} unread={unread} />
  ) : (
    <Attention {...props} backups={[]} unread={unread} />
  )
}

interface Checked {
  unread: string[]
}

function WithBackups(props: Props & Checked) {
  const read = useBackupRows(props.project, props.data, props.unreadable)
  const outside = useOutside(props.project)
  const lines = useBackupLines(read.rows, failingCoverage(read.data?.coverage ?? []), outside?.name)
  return <Attention {...props} backups={lines} />
}

/** One line for each place that stops several backups, as the Data page says it, then one for the
 * rest. */
function useBackupLines(
  rows: (DatabaseRow | DiskRow)[],
  coverage: Coverage[],
  /** The namespace, when it is not a project. */
  outside?: string,
): BackupLine[] {
  const { t, locale } = useI18n()
  const stopped = outages(rows)
  const said = new Set(stopped.flatMap((outage) => outage.rows))
  const failing = rows.filter((row) => row.failing)
  const disks = new Map(rows.flatMap((row) => (row.kind === "disk" ? [[row.claim, row]] : [])))
  // A failing target no failing row stands for, under the name the Data page gives it.
  const others = unlisted(coverage, failing)
  const found = [
    ...failing.filter((row) => !said.has(row)).map((row) => row.name),
    ...others
      .filter((c) => c.target.kind !== "namespace")
      .map((c) => disks.get(c.target.name)?.name ?? c.target.name),
  ]
  // The whole project comes last in a list, where it reads as part of the sentence.
  const alone = found.length === 0
  const all = outside
    ? t(alone ? "project.everythingIn" : "project.andEverythingIn", outside)
    : t(alone ? "dataBackups.whole" : "project.andWholeProject")
  const names = others.some((c) => c.target.kind === "namespace") ? [...found, all] : found
  const last = others
    .flatMap((c) => lastOf(c)?.finishedAt ?? [])
    .toSorted()
    .at(-1)
  const lines = stopped.map((outage) => ({
    key: outage.location,
    title: t("dataBackups.outage", outage.location),
    detail: [
      outage.since ? t("dataBackups.since", formatDayTime(outage.since, locale)) : "",
      t(
        "dataBackups.affects",
        t(
          "common.list",
          outage.rows.map((row) => row.name),
        ),
      ),
    ]
      .filter(Boolean)
      .join(t("common.gap")),
  }))
  if (names.length === 0) return lines
  return [
    ...lines,
    {
      key: "others",
      title: t("project.backupsFailing", names.length),
      detail: [
        t("common.list", names),
        last ? t("project.lastRun", formatDayTime(last, locale)) : "",
      ]
        .filter(Boolean)
        .join(t("common.sep")),
    },
  ]
}

function useProblems(project: string) {
  const query = useQuery(projectProblemsQuery(project))
  const read = reading(query)
  // With the databases' own workloads, which the server's list names too.
  const services = useQuery(projectQuery(project)).data?.services ?? []
  const found = read.state === "known" ? read.data.items : []
  const verdict = useVerdicts(
    found.map((p) => p.diagnosis),
    query.dataUpdatedAt,
  )
  return {
    problems: found.filter((p) => verdict(p.diagnosis) === "problem"),
    services,
    unchecked: read.state === "failed" || (read.state === "known" && partial(read.data)),
  }
}

/** What the server's rules found, for what a person manages here. */
function useGapRows(project: string, data: Project) {
  const outside = useOutside(project)
  const read = reading(useQuery(projectGapsQuery(project)))
  if (outside || read.state !== "known")
    return { broken: [], suggestions: [], unread: !outside && read.state === "failed" }
  const gaps = open(read.data.items)
  return {
    broken: rowsOf(gaps.filter(isBroken), data),
    suggestions: suggestionsOf(gaps, data),
    unread: false,
  }
}

/** Everything the list shows, and whether a read behind it failed. */
function useFound({ project, data, backups, unread }: Props & Checked & Backups) {
  const t = useT()
  const { problems, services, unchecked } = useProblems(project)
  const { suspects, missed, failed } = useSuspects(project)
  const { broken, suggestions, unread: gapsUnread } = useGapRows(project, data)
  return {
    problems,
    services,
    suspects,
    missed,
    broken,
    suggestions,
    unchecked: [
      ...unread,
      unchecked ? t("problems.project") : "",
      gapsUnread ? t("suggestions.title") : "",
      failed ? t("refused.checks") : "",
    ].filter(Boolean),
    nothing: [suspects, problems, backups, broken, suggestions, missed].flat().length === 0,
  }
}

function Attention({ className, ...props }: Props & Checked & Backups) {
  const t = useT()
  const { project, backups } = props
  const { problems, services, suspects, missed, broken, suggestions, unchecked, nothing } =
    useFound(props)
  const editable = useGate(project, "changeServices").open
  if (nothing && !unchecked.length) return null
  const section = (
    <Section id="project-problems" title={t("attention.title")}>
      <Rows project={project} problems={problems} services={services} backups={backups}>
        {suspects.map((suspect) => (
          <SuspectRow key={suspect.key} project={project} suspect={suspect} services={services} />
        ))}
      </Rows>
      <ul className="divide-y divide-v2-border empty:hidden">
        {broken.map((row) => (
          <GapRow key={row.rule} row={row} project={project} editable={editable} health="warn" />
        ))}
        {suggestions.length > 0 ? <Suggestions project={project} rows={suggestions} /> : null}
      </ul>
      {missed.length > 0 ? (
        <div className="px-4 py-3">
          <UnreadKinds errors={missed} />
        </div>
      ) : null}
      {unchecked.length ? (
        <div className="px-4 py-3">
          <ProblemsUnchecked sources={unchecked} />
        </div>
      ) : null}
    </Section>
  )
  return className ? <PageColumn className={className}>{section}</PageColumn> : section
}

/** What services did, the problems, folded past the first few, then the failing backups. */
function Rows({
  project,
  problems,
  services,
  backups,
  children,
}: {
  project: string
  problems: Schemas.ListedProblem[]
  services: Service[]
  backups: BackupLine[]
  /** More rows, before the problems. */
  children: ReactNode
}) {
  const t = useT()
  const phone = useMedia(PHONE)
  const [all, setAll] = useState(false)
  const limit = phone ? PROBLEMS_SHOWN_PHONE : PROBLEMS_SHOWN
  const shown = all || problems.length <= limit + 1 ? problems : problems.slice(0, limit)
  return (
    <>
      <ul className="divide-y divide-v2-border empty:hidden">
        {children}
        {shown.map((problem) =>
          problem.project ? (
            <ProblemGroupRow
              key={problem.id}
              project={project}
              problem={problem}
              services={services.filter((s) => problem.services.some(({ id }) => id === s.id))}
            />
          ) : (
            <li key={problem.id}>
              <ClusterProblem problem={problem} on="project" />
            </li>
          ),
        )}
        {backups.map((line) => (
          <AttentionRow key={line.key} health="warn" title={line.title} detail={line.detail}>
            <Link
              to="/projects/$project/data"
              params={{ project }}
              search={{ tab: "backups" }}
              className={buttonVariants({ variant: "outline", size: "sm" })}
            >
              {t("project.viewBackups")}
            </Link>
          </AttentionRow>
        ))}
      </ul>
      {shown.length < problems.length || all ? (
        <div className="px-2 py-1.5">
          <Button variant="ghost" size="xs" onClick={() => setAll(!all)}>
            {all ? t("services.showFewer") : t("services.showAll", problems.length)}
          </Button>
        </div>
      ) : null}
    </>
  )
}

/** Nothing is broken: the last row, with a quieter button to their page. */
function Suggestions({ project, rows }: { project: string; rows: SuggestionRow[] }) {
  const t = useT()
  const text = useRowText()
  const [first] = rows
  return (
    <AttentionRow
      title={t("project.suggestions", rows.length)}
      detail={first ? text(first).title : undefined}
    >
      <Link
        to="/projects/$project/suggestions"
        params={{ project }}
        className={buttonVariants({ variant: "ghost", size: "sm" })}
      >
        {t("project.viewSuggestions")}
      </Link>
    </AttentionRow>
  )
}
