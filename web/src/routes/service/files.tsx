import type { Schemas } from "@/api/client"
import { useOpenTerminal } from "@/components/open-terminal"
import { UnreadKinds } from "@/components/refused"
import { shortPodName, type Service } from "@/model/service"
import { PodFiles, type FilePlace } from "@/components/pod-files/pod-files"

export type { FilePlace }

/** The files in a service's replicas, or why the replicas are `refused`. */
export function FilesTab({
  project,
  service,
  refused,
  at,
  onGo,
}: {
  project: string
  service: Service
  refused: Schemas.Status[]
  at: FilePlace
  onGo: (place: FilePlace) => void
}) {
  const open = useOpenTerminal()
  const main = new Set(service.containers.filter((c) => !c.init).map((c) => c.name))
  if (!service.pods.length && refused.length) return <UnreadKinds errors={refused} />
  return (
    <PodFiles
      project={project}
      service={service}
      nameOf={(pod) => shortPodName(service, pod)}
      pods={service.pods}
      containersOf={(pod) => pod.containers.filter((c) => main.size === 0 || main.has(c))}
      database={Boolean(service.dataStore)}
      onTerminal={(place, folder) => open.folder(project, service, place, folder)}
      at={at}
      onGo={onGo}
    />
  )
}
