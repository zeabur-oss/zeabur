// Where the person is (the open project, entry, service and section) for the shell, and the links
// every page uses to reach a project entry or a place on a service.
import { useMatches, type RegisteredRouter, type RouteIds } from "@tanstack/react-router"

import type { Schemas } from "@/api/client"
import { addressOf, objectKey, objectPlace, parseRefKey, refKey, type Ref } from "@/lib/objects"
import { servicePlace, type ServicePlace } from "@/lib/page-places"

export type ProjectEntry = "overview" | "data" | "changes" | "create" | "objects" | "settings"

type RouteId = RouteIds<RegisteredRouter["routeTree"]>

export interface Place {
  /** The route the page belongs to (`__root__` when no route matched). */
  route: RouteId
  project?: string
  entry?: ProjectEntry
  dataTab?: "backups"
  problem?: string
  /** `Kind/name` of the service on the service page, or in the project's quick look. */
  service?: string
  /** The tab, or the tab's view, that a link to another service keeps. */
  tab?: ServicePlace
  /** `engine/name` of the database on its page. */
  database?: string
  /** The object store on its page. */
  objectStorage?: string
  /** On the Objects page, what the objects shown belong to: a service, database or object store. */
  root?: Ref
  /** The server on its page. */
  server?: string
}

const entries: Partial<Record<RouteId, ProjectEntry>> = {
  "/projects/$project": "overview",
  "/projects/$project/objects": "objects",
  "/projects/$project/data": "data",
  "/projects/$project/changes": "changes",
  "/projects/$project/suggestions": "overview",
  "/projects/$project/create": "create",
  "/projects/$project/create/$what": "create",
  "/projects/$project/create/template/$template": "create",
  "/projects/$project/create/yaml": "objects",
  "/projects/$project/settings": "settings",
  "/projects/$project/settings/members": "settings",
}

type Match = ReturnType<typeof useMatches>[number]

/** The one service, store or server a page is about; `undefined` on any other page. */
function thingAt(match: Match): Place | undefined {
  const route = match.routeId
  if (match.routeId === "/projects/$project/services/$kind/$name") {
    const { project, kind, name } = match.params
    const { tab, mode } = match.search
    return { route, project, service: `${kind}/${name}`, tab: mode ?? tab }
  }
  if (match.routeId === "/projects/$project/databases/$engine/$name") {
    const { project, engine, name } = match.params
    return { route, project, database: `${engine}/${name}` }
  }
  if (match.routeId === "/projects/$project/object-storage/$name") {
    const { project, name } = match.params
    return { route, project, objectStorage: name }
  }
  if (match.routeId === "/projects/$project/objects") {
    const root = match.search.of ? parseRefKey(match.search.of) : undefined
    return root && { route, project: match.params.project, root }
  }
  if (match.routeId === "/cluster/servers/$server") return { route, server: match.params.server }
  return undefined
}

/** The place, from the route the router matched (the deepest match). */
export function usePlace(): Place {
  return useMatches({
    select: (matches): Place => {
      const match = matches.at(-1)
      if (!match || matches.some((m) => m._notFound)) return { route: "__root__" }
      if (match.routeId === "/problems/$kind")
        return { route: match.routeId, problem: match.params.kind }
      const thing = thingAt(match)
      if (thing) return thing
      const route = match.routeId
      const entry = entries[route]
      if (!entry || !("project" in match.params)) return { route }
      return {
        route,
        project: match.params.project,
        entry,
        dataTab: match.routeId === "/projects/$project/data" ? match.search.tab : undefined,
        service: match.routeId === "/projects/$project" ? match.search.service : undefined,
      }
    },
    structuralSharing: true,
  })
}

export function serviceLink(
  project: string,
  service: { kind: string; name: string },
  {
    tab,
    pod,
    previous,
    container,
    domain,
    route,
  }: {
    tab?: ServicePlace
    pod?: string
    previous?: true
    container?: string
    /** On Networking: the domain whose page opens, and the route it is of where two serve it. */
    domain?: string
    route?: string
  } = {},
) {
  const place = servicePlace(tab)
  return {
    to: "/projects/$project/services/$kind/$name" as const,
    params: { project, kind: service.kind, name: service.name },
    search: {
      tab: place.tab,
      source: place.source,
      mode: place.mode,
      pod,
      previous,
      container,
      domain,
      route,
    },
    hash: place.hash,
  }
}

/** The kind part of a database's address in the interface: its engine, or the provider for a
 * database Zeabur did not create, so it stays apart from a database of the same engine and name. */
export const databaseKind = (database: {
  engine: string
  provider?: string
  unmanaged?: boolean
}) => (database.unmanaged && database.provider ? database.provider : database.engine)

export function databaseLink(
  project: string,
  database: {
    engine: string
    name: string
    provider?: string
    unmanaged?: boolean
  },
  tab?: "backups",
) {
  return {
    to: "/projects/$project/databases/$engine/$name" as const,
    params: {
      project,
      engine: databaseKind(database),
      name: database.name,
    },
    search: { tab },
  }
}

export const objectStorageLink = (project: string, store: { name: string }) => ({
  to: "/projects/$project/object-storage/$name" as const,
  params: { project, name: store.name },
  search: {},
})

/** The service's logs with one replica chosen. */
export const podLogsLink = (
  project: string,
  service: { kind: string; name: string },
  pod: string,
  { previous, container }: { previous?: true; container?: string } = {},
) => serviceLink(project, service, { tab: "logs", pod, previous, container })

/** The objects that a service, database or object store is made of. */
export function objectsLink(project: string, root: Ref) {
  const address = addressOf(root.kind, root.name)
  return {
    to: "/projects/$project/objects" as const,
    params: { project },
    search: {
      of: refKey(root),
      object: address?.group === root.group ? objectKey(address) : undefined,
    },
  }
}

/** One object's YAML, beside the others of `root`. */
export const objectLink = (project: string, object: string, root?: Ref) => ({
  to: "/projects/$project/objects" as const,
  params: { project },
  search: { of: root && refKey(root), object },
})

/** The pod's YAML on the Objects page. */
export const podObjectLink = (project: string, pod: string) => ({
  to: "/projects/$project/objects" as const,
  params: { project },
  search: {
    object: objectKey({
      group: "",
      version: "v1",
      resource: "pods",
      name: pod,
    }),
  },
})

/** The YAML of an object that a finding names. By its plural where that is known, as the Objects
 * page lists it, so the others of its service stand beside it. */
export function yamlLink(project: string, subject: Schemas.ObjectReference) {
  const address = addressOf(subject.kind, subject.name)
  const object = address ? objectKey(address) : objectPlace(subject)?.object
  if (!object) return undefined
  return { to: "/projects/$project/objects" as const, params: { project }, search: { object } }
}

export const claimObjectLink = (project: string, claim: string) => ({
  to: "/projects/$project/objects" as const,
  params: { project },
  search: {
    object: objectKey({
      group: "",
      version: "v1",
      resource: "persistentvolumeclaims",
      name: claim,
    }),
  },
})

export const podEventsLink = (
  project: string,
  service: { kind: string; name: string },
  pod: string,
) => serviceLink(project, service, { tab: "events", pod })
