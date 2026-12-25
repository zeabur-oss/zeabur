// Needs attention: the server's list of what is wrong, the failing backups, and the suggestions.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { Fragment, useState } from "react"

import { isUnreachable, type Schemas } from "@/api/client"
import { projectGapsQuery, projectProblemsQuery, projectQuery } from "@/api/queries"
import { failingCoverage, lastOf, useBackups, type Coverage } from "@/components/backups"
import { useVerdicts } from "@/components/browser-check"
import { ClusterProblem, ProblemsUnchecked } from "@/components/cluster-problem"
import { useDatabases } from "@/components/databases"
import { GapList } from "@/components/gaps"
import { Section } from "@/components/section"
import { useI18n, useSentence, useT } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { PHONE, useMedia } from "@/lib/media"
import { useOutside } from "@/lib/project-name"
import { suggestionsOf } from "@/model/overview"
import { partial } from "@/model/problems"
import { outages, unlisted, type DatabaseRow, type DiskRow } from "@/model/project-backups"
import type { Project, Service } from "@/model/service"
import { AttentionRow } from "@/routes/project/attention-row"
import { ProblemGroupRow } from "@/routes/project/problem-group"
import { useBackupRows } from "@/routes/project/use-backup-rows"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

/** Problems the list shows before "Show all". */
const PROBLEMS_SHOWN = 5
const PROBLEMS_SHOWN_PHONE = 3

interface BackupLine {
  key: string
  title: string
  detail: string
}

interface Props {
  project: string
  data: Project
  unreadable: Schemas.Status[]
  /** Puts it in a page column of its own, above the map. */
  className?: string
}

export function NeedsAttention(props: Props) {
  const coverage = useBackups(props.project).data?.coverage ?? []
  const databases = useDatabases(props.project).data?.items ?? []
  const failing =
    failingCoverage(coverage).length > 0 ||
    databases.some(({ backups: { standing } }) => ["failing", "stalled"].includes(standing.state))
  // The disks behind the backups are read only when a backup fails.
  return failing ? <WithBackups {...props} /> : <Attention {...props} backups={[]} />
}

function WithBackups(props: Props) {
  const read = useBackupRows(props.project, props.data, props.unreadable)
  const lines = useBackupLines(read.rows, failingCoverage(read.data?.coverage ?? []))
  return <Attention {...props} backups={lines} />
}

/** One line for each place that stops several backups, as the Data page says it, then one for the
 * rest. */
function useBackupLines(rows: (DatabaseRow | DiskRow)[], coverage: Coverage[]): BackupLine[] {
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
  const names = others.some((c) => c.target.kind === "namespace")
    ? [...found, t(found.length > 0 ? "project.andWholeProject" : "dataBackups.whole")]
    : found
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
  const { data, dataUpdatedAt, error } = useQuery(projectProblemsQuery(project))
  // With the databases' own workloads, which the server's list names too.
  const services = useQuery(projectQuery(project)).data?.services ?? []
  // While an earlier answer shows, the page's banner says that the cluster does not answer.
  const failed = error !== null && !(data && isUnreachable(error))
  const found = data?.items ?? []
  const verdict = useVerdicts(
    found.map((p) => p.diagnosis),
    dataUpdatedAt,
  )
  return {
    problems: found.filter((p) => verdict(p.diagnosis) === "problem"),
    services,
    unchecked: failed || partial(data),
  }
}

/** The improvements, for what a person manages here. */
function useSuggestions(project: string) {
  const gaps = useQuery(projectGapsQuery(project)).data
  const outside = useOutside(project)
  return !outside && gaps?.items.length ? gaps : undefined
}

function Attention({ project, data, className, backups }: Props & { backups: BackupLine[] }) {
  const t = useT()
  const { problems, services, unchecked } = useProblems(project)
  const suggestions = useSuggestions(project)
  if (problems.length === 0 && backups.length === 0 && !unchecked && !suggestions) return null
  const section = (
    <Section id="project-problems" title={t("attention.title")}>
      <Rows project={project} problems={problems} services={services} backups={backups} />
      {unchecked ? (
        <div className="px-4 py-3">
          <ProblemsUnchecked />
        </div>
      ) : null}
      {suggestions ? <Suggestions project={project} data={data} gaps={suggestions} /> : null}
    </Section>
  )
  return className ? <PageColumn className={className}>{section}</PageColumn> : section
}

/** The problems, folded past the first few, then the failing backups. */
function Rows({
  project,
  problems,
  services,
  backups,
}: {
  project: string
  problems: Schemas.ListedProblem[]
  services: Service[]
  backups: BackupLine[]
}) {
  const t = useT()
  const phone = useMedia(PHONE)
  const [all, setAll] = useState(false)
  const limit = phone ? PROBLEMS_SHOWN_PHONE : PROBLEMS_SHOWN
  const shown = all || problems.length <= limit + 1 ? problems : problems.slice(0, limit)
  return (
    <>
      <ul className="divide-y divide-v2-border empty:hidden">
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

/** Nothing is broken: the last row, with a quieter button. */
function Suggestions({
  project,
  data,
  gaps,
}: {
  project: string
  data: Project
  gaps: Schemas.GapList
}) {
  const t = useT()
  const write = useSentence()
  const [open, setOpen] = useState(false)
  const rows = suggestionsOf(gaps.items)
  const example = rows.map((row) => (row.as === "unchecked" ? undefined : row.gap)).find(Boolean)
  return (
    <Fragment>
      <ul>
        <AttentionRow
          title={t("project.suggestions", rows.length)}
          detail={example ? write(example.message) : undefined}
        >
          <Button variant="ghost" size="sm" onClick={() => setOpen(true)}>
            {t("project.viewSuggestions")}
          </Button>
        </AttentionRow>
      </ul>
      <Drawer
        open={open}
        onOpenChange={setOpen}
        title={t("gap.title")}
        description={t("project.suggestionsBody")}
        closeLabel={t("common.close")}
      >
        <GapList gaps={gaps.items} project={project} document={data} />
        {gaps.errors.length > 0 ? (
          <p className="type-meta text-muted-foreground">{t("gap.unreadable")}</p>
        ) : null}
      </Drawer>
    </Fragment>
  )
}
