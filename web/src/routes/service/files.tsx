import { openShellIn } from "@/lib/dock"
import { shortPodName, type Service } from "@/model/service"
import { PodFiles, type FilePlace } from "@/routes/service/pod-files"

export type { FilePlace }

/** The files in a service's replicas. */
export function FilesTab({
  project,
  service,
  at,
  onGo,
}: {
  project: string
  service: Service
  at: FilePlace
  onGo: (place: FilePlace) => void
}) {
  const main = new Set(service.containers.filter((c) => !c.init).map((c) => c.name))
  return (
    <PodFiles
      project={project}
      nameOf={(pod) => shortPodName(service, pod)}
      pods={service.pods}
      containersOf={(pod) => pod.containers.filter((c) => main.size === 0 || main.has(c))}
      database={Boolean(service.dataStore)}
      onTerminal={(place, folder) => openShellIn(project, service, place, folder)}
      at={at}
      onGo={onGo}
    />
  )
}
