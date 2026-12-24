// The first part of a project's settings: a line for each thing the project has, opening the list
// that the project page shows in a drawer.
import { useQuery, type UseQueryResult } from "@tanstack/react-query"
import { useMemo, useState, type ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { isStatus, type Schemas } from "@/api/client"
import {
  projectAlertsQuery,
  projectGapsQuery,
  projectQuery,
  projectTimelineQuery,
} from "@/api/queries"
import { useBackups } from "@/components/backups"
import { useDatabases } from "@/components/databases"
import { useObjectStorage } from "@/components/object-storage"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { errorsAmong, UnreadList } from "@/components/refused"
import { StatusDot } from "@/components/status"
import { useI18n, useT, type Translate } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { useQuantityFormat } from "@/lib/quantity"
import { isNotInstalled, isRefused } from "@/lib/status"
import { folded } from "@/model/alerts"
import { storageRows, withoutDatabases } from "@/model/database-parts"
import { suggestionsOf } from "@/model/overview"
import {
  backupsLine,
  changesLine,
  countLine,
  disksLine,
  domainsLine,
  suggestionsLine,
  unreadLine,
  unreadOf,
  type SummaryLine,
} from "@/model/project-summary"
import { claimsOf, projectDomains } from "@/model/service"
import { refusedPlaces, useProjectEvents, workloadKinds } from "@/routes/project/data"
import { Activity, ResourceBody, SuggestionList, type ResourcePart } from "@/routes/project/side"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card, CardRow } from "@zeabur-oss/design-system/components/card"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

type RowId = ResourcePart | "changes" | "suggestions"

interface Row {
  id: RowId
  title: string
  /** Absent while it loads. */
  line?: SummaryLine
  /** Why nothing of it was read: the request's error, or what the server says of it. */
  failed?: { error: unknown } | { status: Schemas.Status }
}

type Read = Pick<Row, "line" | "failed">

/** One answer as a row's line: what it says, that it loads, or that it could not be read. */
function readOf<T>(
  t: Translate,
  { data, error, isPending }: Pick<UseQueryResult<T>, "data" | "error" | "isPending">,
  line: (data: T) => SummaryLine | undefined,
): Read {
  if (data !== undefined) return { line: line(data) }
  if (isPending) return {}
  const refused = isStatus(error, 401) || isStatus(error, 403)
  return { line: unreadLine(t, refused ? "refused" : "failed"), failed: { error } }
}

function useDomains(project: string): Read {
  const t = useT()
  return readOf(t, useQuery(projectQuery(project)), (data) =>
    domainsLine(
      t,
      projectDomains(withoutDatabases(data)),
      unreadOf([
        ...errorsAmong(data.errors, [
          ...workloadKinds,
          ...refusedPlaces.endpoints,
          ...refusedPlaces.routes,
        ]),
        ...data.routes.flatMap((route) => route.errors ?? []),
      ]),
    ),
  )
}

function useDisks(project: string): Read {
  const t = useT()
  const { memory } = useQuantityFormat()
  const databases = useDatabases(project)
  return readOf(t, useQuery(projectQuery(project)), (data) => {
    // Which disks are a database's, and so in use, is known with the databases.
    if (databases.isPending) return undefined
    const known = databases.data
    const workloads = errorsAmong(data.errors, workloadKinds)
    const usersUnread =
      !known ||
      unreadOf([...workloads, ...known.errors, ...known.operators.map((o) => o.error)]) !==
        undefined
    return disksLine(
      t,
      storageRows(claimsOf(data), known?.items ?? [], data.owners ?? []),
      memory,
      {
        unread: unreadOf([...workloads, ...errorsAmong(data.errors, refusedPlaces.claims)]),
        usersUnread,
      },
    )
  })
}

function useChanges(project: string): Read {
  const t = useT()
  const { locale } = useI18n()
  return readOf(t, useQuery(projectTimelineQuery(project)), (timeline) =>
    changesLine(t, timeline, (iso) => formatAgo(iso, locale)),
  )
}

function useSuggestions(project: string): Read {
  const t = useT()
  return readOf(t, useQuery(projectGapsQuery(project)), ({ items, errors }) =>
    suggestionsLine(t, suggestionsOf(items).length, unreadOf(errors)),
  )
}

/** A part that most projects do not have: a row only when there is some, or it did not read. */
function useOptional<Item>(
  query: UseQueryResult<{ items: Item[]; error?: Schemas.Status | null }>,
  count: (items: Item[]) => number,
  health?: SummaryLine["health"],
): Read | undefined {
  const t = useT()
  const { data } = query
  if (query.isPending) return undefined
  if (data && data.items.length === 0 && (!data.error || isNotInstalled(data.error)))
    return undefined
  const read = readOf(t, query, ({ items, error }) =>
    countLine(t, count(items), { unread: unreadOf([error]), health }),
  )
  // The lists themselves say why they were refused.
  return data?.error && !isRefused(data.error) ? { ...read, failed: { status: data.error } } : read
}

function useRows(project: string): Row[] {
  const t = useT()
  const domains = useDomains(project)
  const disks = useDisks(project)
  const backups = readOf(t, useBackups(project), (data) => backupsLine(t, data))
  const changes = useChanges(project)
  const suggestions = useSuggestions(project)
  const stores = useOptional(useObjectStorage(project), (items) => items.length)
  const alerts = useOptional(
    useQuery(projectAlertsQuery(project)),
    (items) => folded(items).length,
    "warn",
  )
  return [
    { id: "domains", title: t("common.domains"), ...domains },
    { id: "storage", title: t("projectSummary.disksTitle"), ...disks },
    { id: "backups", title: t("backups.title"), ...backups },
    { id: "changes", title: t("projectSummary.changesTitle"), ...changes },
    { id: "suggestions", title: t("projectSummary.suggestionsTitle"), ...suggestions },
    ...(stores ? [{ id: "objectStorage" as const, title: t("s3.title"), ...stores }] : []),
    ...(alerts ? [{ id: "alerts" as const, title: t("alerts.title"), ...alerts }] : []),
  ]
}

export function ProjectSummary({ project }: { project: string }) {
  const t = useT()
  const rows = useRows(project)
  const [open, setOpen] = useState<RowId>()
  const shown = rows.find((row) => row.id === open)
  return (
    <>
      <Card variant="list">
        {rows.map((row) => (
          <CardRow
            key={row.id}
            label={row.title}
            description={<Line line={row.line} />}
            className="flex-row items-center"
          >
            <Button
              variant="ghost"
              size="sm"
              className="-mr-2.5"
              aria-label={t("projectSummary.openWhat", row.title)}
              onClick={() => setOpen(row.id)}
            >
              {t("projectSummary.open")}
              <CaretRightIcon aria-hidden="true" data-icon="inline-end" />
            </Button>
          </CardRow>
        ))}
      </Card>
      <Drawer
        open={shown !== undefined}
        onOpenChange={(next) => {
          if (!next) setOpen(undefined)
        }}
        title={shown?.title}
        description={shown?.id === "suggestions" ? t("project.suggestionsBody") : undefined}
        closeLabel={t("common.close")}
        size="xl"
      >
        {shown ? <RowBody project={project} row={shown} /> : null}
      </Drawer>
    </>
  )
}

function Line({ line }: { line?: SummaryLine }): ReactNode {
  const t = useT()
  if (!line)
    return (
      <span aria-busy="true" className="flex h-5 items-center">
        <span className="sr-only">{t("common.loading")}</span>
        <Skeleton className="h-3.5 w-32" />
      </span>
    )
  return (
    <span className="flex items-center gap-1.5">
      {line.health ? <StatusDot health={line.health} className="size-1.5" /> : null}
      <span className="min-w-0 wrap-anywhere">{line.text}</span>
    </span>
  )
}

function RowBody({ project, row }: { project: string; row: Row }) {
  const t = useT()
  const document = useQuery(projectQuery(project))
  if (row.failed)
    return "status" in row.failed ? (
      <UnreadList error={row.failed.status} />
    ) : (
      <Problem error={row.failed.error} />
    )
  if (document.data && row.line)
    return <RowList project={project} id={row.id} document={document.data} />
  if (document.isError) return <Problem error={document.error} />
  return <LoadingRows label={t("common.loading")} rows={4} />
}

function RowList({
  project,
  id,
  document,
}: {
  project: string
  id: RowId
  document: Schemas.ProjectDocument
}) {
  const events = useProjectEvents(project)
  const data = useMemo(() => withoutDatabases(document), [document])
  if (id === "suggestions") return <SuggestionList project={project} data={data} />
  if (id === "changes")
    return (
      <Activity
        project={project}
        services={data.services}
        events={events}
        unreadable={document.errors}
        bare
      />
    )
  return <ResourceBody part={id} project={project} data={data} unreadable={document.errors} />
}
