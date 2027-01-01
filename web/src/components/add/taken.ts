import { useQuery } from "@tanstack/react-query"

import { databasesQuery, objectStorageQuery } from "@/api/queries/databases"
import { projectQuery } from "@/api/queries/projects"

/** Names a new service may not take: those of the project's services, endpoints and routes. */
export function useTakenNames(project: string): string[] {
  const view = useQuery(projectQuery(project)).data
  return view
    ? [
        ...view.services.map((s) => s.name),
        ...view.endpoints.map((e) => e.name),
        ...view.routes.map((r) => r.name),
      ]
    : []
}

/** Names a new database or object store may not take: those of the project's databases and stores.
 * Their operators name Secrets after them, `<name>-app` for PostgreSQL and for object storage. */
export function useStoreNames(project: string): string[] {
  const databases = useQuery(databasesQuery(project)).data?.items ?? []
  const stores = useQuery(objectStorageQuery(project)).data?.items ?? []
  return [...databases, ...stores].map((store) => store.name)
}
