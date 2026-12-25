import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link } from "@tanstack/react-router"
import ArrowLeftIcon from "~icons/ph/arrow-left"

import { toProblem, type Schemas } from "@/api/client"
import { projectGapsQuery, projectQuery } from "@/api/queries"
import { GapRow, SkippedRow } from "@/components/gaps"
import { useGate } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { Section } from "@/components/section"
import { useT } from "@/i18n"
import { aboutOne, groups, isBroken, rowsOf } from "@/model/suggestions"
import { serviceId, serviceTitle } from "@/model/service"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"

const route = getRouteApi("/projects/$project/suggestions")

/** The settings a project's services lack, by what a person avoids with them. */
export function SuggestionsPage() {
  const t = useT()
  const { project } = route.useParams()
  const gaps = useQuery(projectGapsQuery(project))
  return (
    <PageColumn width="content" gap="lg" className="my-6 md:my-8">
      <div className="flex flex-col items-start gap-3">
        <Link
          to="/projects/$project"
          params={{ project }}
          className="flex items-center gap-1.5 type-body text-secondary hover:text-main"
        >
          <ArrowLeftIcon className="size-4" aria-hidden="true" />
          {t("project.entry.overview")}
        </Link>
        <PageHeader title={t("suggestions.title")} />
      </div>
      {gaps.data ? (
        <Suggestions list={gaps.data} />
      ) : gaps.error ? (
        <Problem problem={toProblem(gaps.error)} />
      ) : (
        <LoadingRows label={t("common.loading")} rows={4} />
      )}
    </PageColumn>
  )
}

function Suggestions({ list }: { list: Schemas.GapList }) {
  const t = useT()
  const { project } = route.useParams()
  const { service } = route.useSearch()
  const document = useQuery(projectQuery(project)).data
  const editable = useGate(project, "changeServices").open
  const advice = list.items.filter((gap) => !isBroken(gap))
  const shown = service ? aboutOne(advice, service) : advice
  const rows = rowsOf(
    shown.filter((gap) => !gap.skipped),
    document,
  )
  const skipped = rowsOf(
    shown.filter((gap) => gap.skipped),
    document,
  )
  const props = { project, document, editable }
  return (
    <>
      {service ? <OnlyOne project={project} document={document} service={service} /> : null}
      {rows.length > 0 ? (
        <p className="type-body text-pretty text-secondary">{t("suggestions.body")}</p>
      ) : (
        <Nothing />
      )}
      {groups.map((group) => {
        const own = rows.filter((row) => row.group === group)
        return own.length > 0 ? (
          <Section key={group} id={`suggestions-${group}`} title={t(`suggestions.${group}`)}>
            <ul className="divide-y divide-v2-border">
              {own.map((row) => (
                <GapRow key={row.rule} row={row} {...props} />
              ))}
            </ul>
          </Section>
        ) : null
      })}
      {skipped.length > 0 ? (
        <Section id="suggestions-skipped" title={t("suggestions.skipped")}>
          <ul className="divide-y divide-v2-border">
            {skipped.map((row) => (
              <SkippedRow key={row.rule} row={row} project={project} editable={editable} />
            ))}
          </ul>
        </Section>
      ) : null}
      {list.errors.length > 0 ? (
        <p className="type-meta text-muted-foreground">{t("gap.unreadable")}</p>
      ) : null}
    </>
  )
}

/** The page opened from one node of the map. */
function OnlyOne({
  project,
  document,
  service,
}: {
  project: string
  document?: Schemas.Project
  service: string
}) {
  const t = useT()
  const found = document?.services.find((s) => serviceId(s) === service)
  return (
    <p className="flex flex-wrap items-center gap-x-3 gap-y-1 type-body text-main">
      {t(
        "suggestions.about",
        found ? serviceTitle(found) : service.slice(service.indexOf("/") + 1),
      )}
      <Link
        to="/projects/$project/suggestions"
        params={{ project }}
        className="text-secondary underline hover:text-main"
      >
        {t("suggestions.all")}
      </Link>
    </p>
  )
}

function Nothing() {
  const t = useT()
  return (
    <Empty variant="outline">
      <EmptyHeader>
        <EmptyMedia>
          <Illustration kind="empty" seed="suggestions" />
        </EmptyMedia>
        <EmptyTitle>{t("suggestions.none")}</EmptyTitle>
        <EmptyDescription>{t("suggestions.noneBody")}</EmptyDescription>
      </EmptyHeader>
    </Empty>
  )
}
