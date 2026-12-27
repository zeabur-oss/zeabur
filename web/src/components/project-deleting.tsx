import { EmptyLine } from "@zeabur-oss/design-system/components/empty"
import { Card } from "@zeabur-oss/design-system/components/card"
import { StatusDot } from "@/components/status"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Section } from "@zeabur-oss/design-system/components/section"
import { PageState } from "@/components/page-state"
// The page of a project whose Namespace is Terminating: how the deletion is going and what still
// cleans up. When it stalls, Force delete, a plan that removes the finalizers.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import { Link } from "@tanstack/react-router"
import TrashIcon from "~icons/ph/trash"

import type { Schemas } from "@/api/client"
import { isStatus } from "@/api/client"
import { deletionFallbackQuery, namespaceQuery, POLL } from "@/api/queries"
import { DocsLink } from "@/components/docs-link"
import { EmptyPage } from "@/components/empty-page"
import { usePlanner } from "@/components/plan/planner"

import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { useNow } from "@/lib/page-visible"
import { useProjectSummary } from "@/lib/project-name"
import { projectTitle } from "@/model/project"
import { heldKind } from "@/model/project-deletion"

/** Whether the project is being deleted. The last answer stays when the Namespace is gone. */
export const useDeletion = (project: string) => !!useProjectSummary(project)?.deleting

export function ProjectDeleting({ project }: { project: string }) {
  const [gone, setGone] = useState(false)
  const namespace = useQuery({
    ...namespaceQuery(project),
    enabled: !gone,
    refetchInterval: (query) => (isStatus(query.state.error, 404) ? false : POLL),
    retry: false,
  })
  const title = projectTitle(namespace.data, project)
  const list = useQuery(deletionFallbackQuery(gone ? null : namespace.error))
  const missing =
    namespace.isError &&
    list.isFetchedAfterMount &&
    list.isSuccess &&
    !list.data.items.some((p) => p.name === project)
  if (!gone && (isStatus(namespace.error, 404) || missing)) setGone(true)
  return (
    <PageColumn width="content" className="mt-6 mb-20 md:mt-8">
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
    <EmptyPage icon={TrashIcon} title={t("deleting.gone", title)} role="status">
      <Link to="/projects" className={buttonVariants({ variant: "secondary" })}>
        {t("deleting.toProjects")}
      </Link>
    </EmptyPage>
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
          <Card>
            <EmptyLine>{t("deleting.heldUnread")}</EmptyLine>
          </Card>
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
      note={t("deleting.wait")}
      action={stalled ? <Why /> : undefined}
    >
      <Card>
        <ul className="divide-y divide-rule">
          {held.map((h) => (
            <ListRow
              key={`${h.resource}.${h.group}/${h.name}`}
              translate="no"
              leading={<StatusDot health={stalled ? "warn" : "progress"} />}
              title={h.name}
              description={heldKind(h)}
            />
          ))}
        </ul>
        {stalled ? <ForceDelete project={project} /> : null}
      </Card>
    </Section>
  )
}

function ForceDelete({ project }: { project: string }) {
  const t = useT()
  const planner = usePlanner(project, undefined, true)
  return (
    <ListRow
      as="div"
      title={t("deleting.stuck")}
      description={t("deleting.forceHint")}
      actions={
        <>
          <Button
            variant="secondary-destructive"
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
        </>
      }
    />
  )
}
