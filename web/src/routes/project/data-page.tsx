// The project's data: its disks and backups, on one page with an address of its own.
import { getRouteApi } from "@tanstack/react-router"

import { PageTabsList } from "@/components/page-tabs"
import { useT } from "@/i18n"
import { Backups } from "@/routes/project/backups"
import { ProjectData } from "@/routes/project/data"
import { Disks } from "@/routes/project/disks"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { Tabs, TabsContent, TabsTrigger } from "@zeabur-oss/design-system/components/tabs"

const route = getRouteApi("/projects/$project/data")

export function DataPage() {
  const { project } = route.useParams()
  const { tab = "disks" } = route.useSearch()
  const navigate = route.useNavigate()
  const t = useT()
  return (
    <ProjectData project={project}>
      {(data, unreadable) => (
        <PageColumn width="content" gap="sm" className="my-6 md:my-8">
          <PageHeader title={t("project.entry.data")} />
          <Tabs
            variant="page"
            value={tab}
            onValueChange={(next) =>
              void navigate({ search: { tab: next === "backups" ? next : undefined } })
            }
          >
            <PageTabsList ruled>
              <TabsTrigger value="disks">{t("data.disks")}</TabsTrigger>
              <TabsTrigger value="backups">{t("backups.title")}</TabsTrigger>
            </PageTabsList>
            <TabsContent value="disks" className="mt-6">
              <div className="flex flex-col gap-6">
                <Disks project={project} data={data} unreadable={unreadable} />
              </div>
            </TabsContent>
            <TabsContent value="backups" className="mt-6">
              <Backups project={project} data={data} unreadable={unreadable} />
            </TabsContent>
          </Tabs>
        </PageColumn>
      )}
    </ProjectData>
  )
}
