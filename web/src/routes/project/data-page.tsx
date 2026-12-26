// The project's data: its disks and backups, on one page with an address of its own.
import { getRouteApi } from "@tanstack/react-router"

import { Backups } from "@/routes/project/backups"
import { DataTabs, ProjectData } from "@/routes/project/data"
import { Disks } from "@/routes/project/disks"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { TabsContent } from "@zeabur-oss/design-system/components/tabs"

const route = getRouteApi("/projects/$project/data")

export function DataPage() {
  const { project } = route.useParams()
  const { tab = "disks" } = route.useSearch()
  const navigate = route.useNavigate()
  return (
    <ProjectData project={project}>
      {(data, unreadable) => (
        <PageColumn width="content" className="my-6 md:my-8">
          <div className="flex flex-col gap-3">
            <DataTabs tab={tab} navigate={navigate}>
              <TabsContent value="disks" className="mt-6">
                <div className="flex flex-col gap-6">
                  <Disks project={project} data={data} unreadable={unreadable} />
                </div>
              </TabsContent>
              <TabsContent value="backups" className="mt-6">
                <Backups project={project} data={data} unreadable={unreadable} />
              </TabsContent>
            </DataTabs>
          </div>
        </PageColumn>
      )}
    </ProjectData>
  )
}
