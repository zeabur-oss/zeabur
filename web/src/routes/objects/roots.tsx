// What the objects of a project belong to, as people know it: its services, databases and object
// stores with their names, states and replicas.
import { useQuery } from "@tanstack/react-query"
import type { LinkProps } from "@tanstack/react-router"
import { useMemo, type ReactNode } from "react"
import DatabaseIcon from "~icons/ph/database"
import HardDrivesIcon from "~icons/ph/hard-drives"

import type { Schemas } from "@/api/client"
import { databasesQuery, objectStorageQuery } from "@/api/queries/databases"
import { projectQuery } from "@/api/queries/projects"
import { ServiceIcon } from "@/components/service-icon"
import { addressOf, refId, workloadRef, type Ref } from "@/lib/objects"
import { resourceOf } from "@/lib/status"
import { databaseLink, objectStorageLink, serviceLink } from "@/lib/place"
import { databaseRef, type DatabaseSummary } from "@/model/databases"
import { storeAddress, storeRef, type ObjectStorage } from "@/model/object-storage"
import { storeTitle } from "@/model/rename"
import { serviceTitle, statusOf, type Health, type Service } from "@/model/service"

export interface Root {
  ref: Ref
  resource?: string
  title: string
  icon: ReactNode
  link: LinkProps
  health: Health
  pods: string[]
}

const names = (pods: readonly { name: string }[]) => pods.map((pod) => pod.name)

const ofService = (project: string, service: Service): Root => ({
  ref: workloadRef(service),
  title: serviceTitle(service),
  icon: <ServiceIcon service={service} />,
  link: serviceLink(project, service),
  health: statusOf(service).health,
  pods: names(service.pods),
})

const ofDatabase = (project: string, database: DatabaseSummary): Root => ({
  ref: databaseRef(database),
  resource: database.resource,
  title: storeTitle(database),
  icon: <DatabaseIcon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />,
  link: databaseLink(project, database),
  health: database.status.health,
  pods: names(database.pods),
})

const ofStore = (project: string, store: ObjectStorage): Root => ({
  ref: storeRef(store),
  resource: storeAddress(store).resource,
  title: storeTitle(store),
  icon: <HardDrivesIcon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />,
  link: objectStorageLink(project, store),
  health: store.status.health,
  pods: names(store.pods),
})

export type Roots = Map<string, Root>

/** The services, databases and object stores of the project by `refId`. */
export function useRoots(project: string): Roots {
  const services = useQuery({ ...projectQuery(project), select: undefined }).data?.services
  const databases = useQuery(databasesQuery(project)).data?.items
  const stores = useQuery(objectStorageQuery(project)).data?.items
  return useMemo(() => {
    const all = [
      ...(services ?? []).map((service) => ofService(project, service)),
      ...(databases ?? []).map((database) => ofDatabase(project, database)),
      ...(stores ?? []).map((store) => ofStore(project, store)),
    ]
    return new Map(all.map((root) => [refId(root.ref), root]))
  }, [project, services, databases, stores])
}

/** Discovery supplies custom kinds. Built-in workloads have their own lists. */
export function rootUnread(error: Schemas.Status, ref: Ref, root?: Root) {
  if (error.code === 404) return false
  const known = addressOf(ref.kind, ref.name)
  if (known && known.group === ref.group)
    return resourceOf(error) === [known.resource, ref.group].filter(Boolean).join(".")
  if (!error.details?.kind) return true
  return (
    error.details.group === ref.group && (!root?.resource || error.details.kind === root.resource)
  )
}

/** What runs a replica. */
export const rootOf = (roots: Roots, pod: string): Root | undefined =>
  [...roots.values()].find(({ pods }) => pods.includes(pod))
