import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link, type LinkProps } from "@tanstack/react-router"
import { useMemo } from "react"
import CaretRightIcon from "~icons/ph/caret-right"
import ClockCounterClockwiseIcon from "~icons/ph/clock-counter-clockwise"

import { isUnread, type Schemas } from "@/api/client"
import { projectQuery, projectChangesQuery, withoutOwnedJobs } from "@/api/queries"
import { useDatabases } from "@/components/databases"
import { EmptyPage, NothingFound } from "@/components/empty-page"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { RefusedSome, Unusable } from "@/components/refused"
import { useI18n, useSentence, useT } from "@/i18n"
import { databaseKind, databaseLink, serviceLink } from "@/lib/place"
import { shownZone } from "@/lib/stores"
import { workloadsOf } from "@/model/database-parts"
import { daysOf, versionsOf, workloadKey } from "@/model/project-changes"
import { serviceTitle } from "@/model/service"
import { writerOf } from "@/routes/project/side"
import { Row } from "@/routes/service/deployment-row"
import { Card } from "@zeabur-oss/design-system/components/card"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { Select } from "@zeabur-oss/design-system/components/select"

const route = getRouteApi("/projects/$project/changes")

type Entry = Schemas.TimelineEntry

interface Changed {
  title: string
  /** Where its changes can be read and rolled back. */
  link: LinkProps
}

/** Each workload of the project as the panel names it: its service, or the database it runs. */
function useChanged(project: string): Map<string, Changed> {
  const { data } = useQuery({ ...projectQuery(project), select: undefined })
  const databases = useDatabases(project).data?.items
  return useMemo(() => {
    const named = new Map<string, Changed>()
    for (const service of data ? withoutOwnedJobs(data).services : [])
      named.set(workloadKey(service), {
        title: serviceTitle(service),
        link: serviceLink(project, service, { tab: "deployments" }),
      })
    for (const database of data ? (databases ?? []) : [])
      for (const workload of data ? workloadsOf(database, data) : [])
        named.set(workloadKey(workload), {
          title: database.name,
          link: databaseLink(project, { name: database.name, engine: databaseKind(database) }),
        })
    return named
  }, [data, databases, project])
}

/** What changed in the project's services, by whom, by day. */
export function ChangesPage() {
  const t = useT()
  const { project } = route.useParams()
  const { service } = route.useSearch()
  const navigate = route.useNavigate()
  const named = useChanged(project)
  const timeline = useQuery(projectChangesQuery(project, service))
  const choose = (value?: string) =>
    void navigate({ search: { service: value || undefined }, replace: true })
  const choices = [
    { value: "", label: t("projectChanges.allServices") },
    ...[...named]
      .map(([value, { title }]) => ({ value, label: title }))
      .toSorted((a, b) => a.label.localeCompare(b.label)),
  ]
  return (
    <PageColumn width="content" gap="lg" className="my-6 md:my-8">
      <PageHeader
        title={t("project.entry.changes")}
        actions={
          <Select
            size="sm"
            aria-label={t("projectChanges.service")}
            value={service ?? ""}
            onValueChange={choose}
            items={choices}
          />
        }
      />
      {timeline.data ? (
        <>
          <Unread errors={timeline.data.errors} />
          {timeline.data.items.length > 0 ? (
            <>
              <Days project={project} entries={timeline.data.items} named={named} />
              <p className="text-xs text-tertiary">
                {t(timeline.data.truncated ? "projectChanges.newestOnly" : "projectChanges.held")}
              </p>
            </>
          ) : service ? (
            <NothingFound
              title={t("projectChanges.noneOf", named.get(service)?.title)}
              clear={t("projectChanges.showAll")}
              onClear={() => choose()}
            />
          ) : (
            <EmptyPage
              icon={ClockCounterClockwiseIcon}
              title={t("projectChanges.none")}
              text={t("projectChanges.held")}
            />
          )}
        </>
      ) : isUnread(timeline) ? (
        <Problem error={timeline.error} />
      ) : (
        <LoadingRows label={t("common.loading")} rows={6} />
      )}
    </PageColumn>
  )
}

/** What was not read. The events are not among the changes. */
function Unread({ errors }: { errors: Schemas.Status[] }) {
  const missing = errors.filter((error) => error.details?.kind !== "events")
  if (missing.length === 0) return null
  return (
    <div>
      <RefusedSome errors={missing} />
      <Unusable errors={missing} />
    </div>
  )
}

function Days({
  project,
  entries,
  named,
}: {
  project: string
  entries: readonly Entry[]
  named: Map<string, Changed>
}) {
  const t = useT()
  const { locale } = useI18n()
  const timeZone = shownZone()
  const year = new Date().getFullYear()
  const nameOf = (day: string, ago: number) => {
    if (ago === 0) return t("projectChanges.today")
    if (ago === 1) return t("projectChanges.yesterday")
    return new Intl.DateTimeFormat(locale, {
      month: "long",
      day: "numeric",
      year: day.startsWith(`${year}-`) ? undefined : "numeric",
      timeZone: "UTC",
    }).format(new Date(day))
  }
  return daysOf(entries, Date.now(), timeZone).map(({ day, ago, items }) => (
    <section key={day} aria-label={nameOf(day, ago)} className="flex flex-col gap-3">
      <h2 className="type-body font-medium text-main">{nameOf(day, ago)}</h2>
      <Card variant="list">
        <ul className="divide-y divide-v2-border">
          {items.map((entry, i) => (
            // oxlint-disable-next-line react/no-array-index-key -- Two writes can have one time.
            <li key={`${entry.at}/${workloadKey(entry.workload)}/${i}`}>
              <Change
                entry={entry}
                changed={
                  named.get(workloadKey(entry.workload)) ?? {
                    title: entry.workload.name,
                    link: serviceLink(project, entry.workload, { tab: "deployments" }),
                  }
                }
              />
            </li>
          ))}
        </ul>
      </Card>
    </section>
  ))
}

function Change({ entry, changed }: { entry: Entry; changed: Changed }) {
  const t = useT()
  const write = useSentence()
  const { locale } = useI18n()
  const time = new Intl.DateTimeFormat(locale, {
    hour: "2-digit",
    hourCycle: "h23",
    minute: "2-digit",
    timeZone: shownZone(),
  }).format(new Date(entry.at))
  return (
    <Row
      title={
        <>
          <span translate="no">{changed.title}</span>
          <span>{(entry.changed ?? []).map(write).join(t("common.sep"))}</span>
        </>
      }
      facts={[
        <time key="at" dateTime={entry.at}>
          {time}
        </time>,
        writerOf(t, entry.writer),
        ...(entry.images ?? []).map((image) => (
          <span key={image.before} className="type-mono" translate="no">
            {versionsOf(image).join(" → ")}
          </span>
        )),
      ]}
      actions={
        <Link
          {...changed.link}
          className="flex items-center gap-0.5 rounded text-xs font-medium text-secondary hover:text-main"
          aria-label={t("projectChanges.viewOf", changed.title)}
        >
          {t("projectChanges.view")}
          <CaretRightIcon className="size-3.5" aria-hidden="true" />
        </Link>
      }
    />
  )
}
