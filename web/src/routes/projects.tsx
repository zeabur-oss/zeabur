import { useQuery } from "@tanstack/react-query"
import { getRouteApi, useNavigate } from "@tanstack/react-router"

import { isStatus, toProblem } from "@/api/client"
import { projectsQuery } from "@/api/queries"
import { NewProjectButton } from "@/components/new-project"
import { OtherServices } from "@/components/other-services"
import { Problem } from "@/components/problem"
import { ProjectCollection } from "@/components/project-card"
import { useT } from "@/i18n"
import { readable } from "@/model/project"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

const route = getRouteApi("/projects")

/** No project to show; one who may not create projects is sent to an admin. */
function NoProjects({ denied }: { denied: boolean }) {
  const t = useT()
  return (
    <Empty size="sm">
      <EmptyHeader>
        <EmptyMedia>
          <Illustration kind="empty" seed="projects" />
        </EmptyMedia>
        <EmptyTitle>{t("cluster.noProjects")}</EmptyTitle>
        <EmptyDescription>
          {denied ? t("projects.noneDenied") : t("projects.noneBody")}
        </EmptyDescription>
      </EmptyHeader>
    </Empty>
  )
}

function HiddenProjects({ count }: { count: number }) {
  const t = useT()
  if (count === 0) return null
  return <p className="type-meta text-muted-foreground">{t("projects.hidden", count)}</p>
}

export function ProjectsPage() {
  const t = useT()
  const search = route.useSearch()
  const navigate = useNavigate({ from: "/projects" })
  const projects = useQuery({ ...projectsQuery, refetchOnWindowFocus: "always" })
  const all = projects.data?.items ?? []
  const items = readable(all)
  const hidden = all.length - items.length
  const adopted = items.filter((p) => p.adopted)

  return (
    <PageColumn gap="lg" className="mt-6 mb-12 md:mt-8">
      <PageHeader
        title={t("projects.title")}
        actions={
          projects.data ? (
            <NewProjectButton canCreate={projects.data.canCreate} taken={all.map((p) => p.name)} />
          ) : undefined
        }
      />
      {projects.isPending ? (
        <Skeleton variant="card" className="h-50" />
      ) : projects.isError ? (
        isStatus(projects.error, 403) ? (
          <Empty variant="outline">
            <EmptyHeader>
              <EmptyMedia>
                <Illustration kind="forbidden" />
              </EmptyMedia>
              <EmptyTitle>{t("projects.forbiddenTitle")}</EmptyTitle>
              <EmptyDescription>{toProblem(projects.error).detail}</EmptyDescription>
            </EmptyHeader>
          </Empty>
        ) : (
          <Problem error={projects.error} />
        )
      ) : (
        <>
          {adopted.length > 0 ? (
            <ProjectCollection
              projects={adopted}
              label={t("projects.title")}
              search={search}
              onSearch={(patch) =>
                void navigate({ search: (previous) => ({ ...previous, ...patch }), replace: true })
              }
            />
          ) : (
            <NoProjects denied={projects.data.canCreate.denied === true} />
          )}
          <HiddenProjects count={hidden} />
          <OtherServices items={items} />
        </>
      )}
    </PageColumn>
  )
}
