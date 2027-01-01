import { useQuery } from "@tanstack/react-query"
import { getRouteApi, useNavigate } from "@tanstack/react-router"
import FolderIcon from "~icons/ph/folder-simple"
import LockSimpleIcon from "~icons/ph/lock-simple"

import { isStatus, toProblem, isUnread } from "@/api/client"
import { projectsQuery } from "@/api/queries/projects"
import { EmptyPage } from "@/components/empty-page"
import { NewProjectButton } from "@/components/new-project"
import { OtherServices } from "@/components/other-services"
import { Problem } from "@/components/problem"
import { ProjectCollection } from "@/components/project-card"
import { useT } from "@/i18n"
import { readable } from "@/model/project"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

const route = getRouteApi("/projects")

/** No project to show; one who may not create projects is sent to an admin. */
function NoProjects({ denied }: { denied: boolean }) {
  const t = useT()
  return (
    <EmptyPage
      icon={FolderIcon}
      title={t("cluster.noProjects")}
      text={t(denied ? "projects.noneDenied" : "home.firstProject.body")}
    />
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
      ) : isUnread(projects) ? (
        isStatus(projects.error, 403) ? (
          <EmptyPage
            icon={LockSimpleIcon}
            title={t("projects.forbiddenTitle")}
            text={toProblem(projects.error).detail}
          />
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
