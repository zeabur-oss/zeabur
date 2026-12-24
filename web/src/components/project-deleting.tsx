// The page of a project whose Namespace is Terminating: how the deletion is going and what still
// cleans up. When it stalls, Force delete, a plan that removes the finalizers.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { isStatus } from "@/api/client"
import { namespaceQuery, projectsQuery } from "@/api/queries"
import { DocsLink } from "@/components/docs-link"
import { usePlanner } from "@/components/plan/planner"
import { Entry, PageState, Section } from "@/components/section"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import {
  Empty,
  EmptyContent,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { useNow } from "@/lib/page-visible"
import { useProjectSummary } from "@/lib/project-name"
import { projectTitle } from "@/model/project"
import { heldKind } from "@/model/project-deletion"

const POLL_MS = 5_000

/** Whether the project is being deleted, or was while this page was open and has left the list. */
export function useDeletion(project: string): boolean {
  const summary = useProjectSummary(project)
  const [seen, setSeen] = useState<string>()
  if (summary?.deleting && seen !== project) setSeen(project)
  return summary ? !!summary.deleting : seen === project
}

export function ProjectDeleting({ project }: { project: string }) {
  const summary = useProjectSummary(project)
  const [title] = useState(projectTitle(summary, project))
  const namespace = useQuery({
    ...namespaceQuery(project),
    refetchInterval: (query) => (isStatus(query.state.error, 404) ? false : POLL_MS),
    retry: false,
  })
  // The person's role can go before the Namespace does; then only the project list tells.
  useQuery({ ...projectsQuery, refetchInterval: namespace.isError ? POLL_MS : false })
  const gone = !summary || isStatus(namespace.error, 404)
  return (
    <PageColumn width="content" gap="xl" className="mt-6 mb-20 md:mt-8">
      {gone ? (
        <Gone title={title} />
      ) : (
        <Progress project={project} title={title} state={namespace.data?.deleting ?? undefined} />
      )}
    </PageColumn>
  )
}

function Gone({ title }: { title: string }) {
  const t = useT()
  return (
    <Empty role="status">
      <EmptyHeader>
        <EmptyMedia>
          <Illustration kind="empty" seed="projects" />
        </EmptyMedia>
        <EmptyTitle>{t("deleting.gone", title)}</EmptyTitle>
      </EmptyHeader>
      <EmptyContent>
        <Link to="/projects" className={buttonVariants({ variant: "outline" })}>
          {t("deleting.toProjects")}
        </Link>
      </EmptyContent>
    </Empty>
  )
}

function Progress({
  project,
  title,
  state,
}: {
  project: string
  title: string
  state?: Schemas.ProjectDeleting
}) {
  const t = useT()
  const stalled = state?.stalled ?? false
  return (
    <>
      <div className="flex flex-col gap-1.5">
        <PageHeader title={<span translate="no">{title}</span>} />
        <PageState
          health={stalled ? "warn" : "progress"}
          sentence={<span role="status">{t(stalled ? "deleting.slow" : "deleting.underWay")}</span>}
        >
          {state ? <Since state={state} /> : null}
        </PageState>
      </div>
      {state && state.held.length > 0 ? (
        <Held project={project} held={state.held} stalled={stalled} />
      ) : stalled ? (
        <Section id="deleting-held" title={t("deleting.held")} action={<Why />}>
          <p className="px-5 py-4 type-body text-secondary">{t("deleting.heldUnread")}</p>
        </Section>
      ) : null}
    </>
  )
}

/** Outside the live region: it changes every minute. */
function Since({ state }: { state: Schemas.ProjectDeleting }) {
  const t = useT()
  const { locale } = useI18n()
  const now = useNow(15_000)
  const left = state.remaining.reduce((sum, r) => sum + r.count, 0)
  const since = t("deleting.since", formatAgo(state.startedAt, locale, now))
  return <span>{left > 0 ? [since, t("deleting.left", left)].join(t("common.sep")) : since}</span>
}

function Why() {
  const t = useT()
  return (
    <DocsLink page="configure/delete-project" anchor={t("deleting.docsAnchor")}>
      {t("deleting.docs")}
    </DocsLink>
  )
}

function Held({
  project,
  held,
  stalled,
}: {
  project: string
  held: Schemas.HeldObject[]
  stalled: boolean
}) {
  const t = useT()
  return (
    <Section
      id="deleting-held"
      title={t("deleting.held")}
      count={held.length}
      description={t("deleting.wait")}
      action={stalled ? <Why /> : undefined}
    >
      <ul className="divide-y divide-v2-border">
        {held.map((h) => (
          <li key={`${h.resource}.${h.group}/${h.name}`} translate="no">
            <Entry health={stalled ? "warn" : "progress"} title={h.name}>
              <p className="text-secondary">{heldKind(h)}</p>
            </Entry>
          </li>
        ))}
      </ul>
      {stalled ? <ForceDelete project={project} /> : null}
    </Section>
  )
}

function ForceDelete({ project }: { project: string }) {
  const t = useT()
  const planner = usePlanner(project, undefined, true)
  return (
    <div className="flex flex-col gap-x-6 gap-y-3 px-5 py-4 sm:flex-row sm:items-center">
      <div className="flex min-w-0 flex-1 flex-col gap-1.5 type-body">
        <p className="font-medium text-main">{t("deleting.stuck")}</p>
        <p className="text-secondary">{t("deleting.forceHint")}</p>
      </div>
      <Button
        variant="outline"
        size="sm"
        className="self-start sm:self-center"
        onClick={() =>
          planner.plan({
            title: t("title.forceDeleteProject", project),
            changes: [{ op: "forceDeleteProject" }],
          })
        }
      >
        {t("deleting.force")}
      </Button>
      {planner.dialog}
    </div>
  )
}
