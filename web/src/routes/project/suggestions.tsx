import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"
import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link } from "@tanstack/react-router"
import ArrowLeftIcon from "~icons/ph/arrow-left"
import CheckCircleIcon from "~icons/ph/check-circle"

import { isUnread, toProblem, type Schemas } from "@/api/client"
import { projectGapsQuery, projectQuery } from "@/api/queries"
import { Refusal } from "@/components/add/create-form"
import { EmptyPage } from "@/components/empty-page"
import { GapRow, SkippedRow, useSkip } from "@/components/gaps"
import { useGate } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { aboutOne, suggestionsOf } from "@/model/suggestions"
import { serviceId, serviceTitle } from "@/model/service"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"

const route = getRouteApi("/projects/$project/suggestions")

/** What can lose a project's data or lets more connect than it needs, and what was skipped. */
export function SuggestionsPage() {
  const t = useT()
  const { project } = route.useParams()
  const gaps = useQuery(projectGapsQuery(project))
  return (
    <PageColumn width="content" className="my-6 md:my-8">
      <div className="flex flex-col items-start gap-3">
        <Link
          to="/projects/$project"
          params={{ project }}
          className={buttonVariants({ variant: "ghost", className: "-ms-3" })}
        >
          <ArrowLeftIcon className="size-4" aria-hidden="true" />
          {t("project.entry.overview")}
        </Link>
        <PageHeader title={t("suggestions.title")} />
      </div>
      {isUnread(gaps) ? (
        <Problem problem={toProblem(gaps.error)} />
      ) : gaps.data ? (
        <Suggestions list={gaps.data} />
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
  const skip = useSkip(project)
  const shown = service ? aboutOne(list.items, service) : list.items
  const of = (skipped: boolean) =>
    suggestionsOf(
      shown.filter((gap) => gap.skipped === skipped),
      document,
    )
  const rows = of(false)
  const skipped = of(true)
  return (
    <>
      <Refusal problem={skip.refusal} />
      {skip.dialog}
      {service ? <OnlyOne project={project} document={document} service={service} /> : null}
      {rows.length > 0 ? (
        <Card>
          <ul>
            {rows.map((row) => (
              <GapRow key={row.rule} row={row} project={project} editable={editable} skip={skip} />
            ))}
          </ul>
        </Card>
      ) : (
        <Nothing />
      )}
      {skipped.length > 0 ? (
        <Section id="suggestions-skipped" title={t("suggestions.skipped")}>
          <Card>
            <ul>
              {skipped.map((row) => (
                <SkippedRow key={row.rule} row={row} editable={editable} skip={skip} />
              ))}
            </ul>
          </Card>
        </Section>
      ) : null}
      {list.errors.length > 0 ? (
        <p className="type-meta text-secondary">{t("gap.unreadable")}</p>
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
    <EmptyPage
      icon={CheckCircleIcon}
      title={t("suggestions.none")}
      text={t("suggestions.noneBody")}
    />
  )
}
