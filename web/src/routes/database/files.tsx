import { serverContainer, type Database } from "@/model/databases"
import { PodFiles, type FilePlace } from "@/routes/service/pod-files"

/** The files of a database's server in each member. */
export function DatabaseFiles({
  project,
  database,
  at,
  onGo,
}: {
  project: string
  database: Database
  at: FilePlace
  onGo: (place: FilePlace) => void
}) {
  const server = serverContainer[database.engine]
  return (
    <PodFiles
      project={project}
      nameOf={(pod) => pod.name.replace(`${database.name}-`, "")}
      pods={database.pods}
      containersOf={(pod) =>
        pod.containers.length === 0 || pod.containers.includes(server) ? [server] : pod.containers
      }
      database
      at={at}
      onGo={onGo}
    />
  )
}
