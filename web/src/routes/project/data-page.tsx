// The project's data: its disks, on one page with an address of its own.
import { getRouteApi } from "@tanstack/react-router"

import { useT } from "@/i18n"
import { ProjectData } from "@/routes/project/data"
import { Disks } from "@/routes/project/disks"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@zeabur-oss/design-system/components/tabs"

const route = getRouteApi("/projects/$project/data")

export function DataPage() {
  const { project } = route.useParams()
  const t = useT()
  return (
    <ProjectData project={project}>
      {(data, unreadable) => (
        <PageColumn width="content" gap="lg" className="my-6 md:my-8">
          <PageHeader title={t("project.entry.data")} />
          <Tabs variant="page" defaultValue="disks">
            <TabsList>
              <TabsTrigger value="disks">{t("data.disks")}</TabsTrigger>
            </TabsList>
            <TabsContent value="disks" className="mt-6">
              <div className="flex flex-col gap-6">
                <Disks project={project} data={data} unreadable={unreadable} />
              </div>
            </TabsContent>
          </Tabs>
        </PageColumn>
      )}
    </ProjectData>
  )
}
