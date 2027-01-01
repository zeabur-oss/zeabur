import { queryOptions } from "@tanstack/react-query"

import * as zeabur from "@/api/zeabur"
import { POLL } from "@/api/query-client"

/** Encoded length of the objects in one request, so its address stays below the 8 KiB many proxies accept. */
const OBJECTS_LENGTH = 6000

/** `objects` as comma-separated lists that each fit in one request. */
export function objectLists(objects: readonly string[]): string[] {
  const lists: string[] = []
  for (const object of objects) {
    const longer = [...lists.slice(-1), object].join(",")
    if (encodeURIComponent(longer).length > OBJECTS_LENGTH) lists.push(object)
    else lists.splice(-1, 1, longer)
  }
  return lists
}

export const configMapsQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "configmaps"],
    queryFn: async ({ signal }) => await zeabur.listConfigMaps(project, { signal }),
  })

/** The project's Secrets by name and the names of their keys. */
export const secretKeysQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "secret-keys"],
    queryFn: async ({ signal }) => await zeabur.listSecretKeys(project, { signal }),
  })

/** `kinds` are `<group>/<resource>` (`core` for the core group); `all` reads every kind controllers
 * do not generate. */
export interface ObjectsRead {
  kinds?: string[]
  all?: boolean
  /** Only objects with this label, `<key>=<value>`. */
  label?: string
}

export const objectsQuery = (project: string, read: ObjectsRead = {}) =>
  queryOptions({
    queryKey: [
      "project",
      project,
      "objects",
      read.all ? "*" : (read.kinds ?? []).join(","),
      ...(read.label ? [read.label] : []),
    ],
    queryFn: async ({ signal }) =>
      await zeabur.listObjects(
        project,
        {
          kinds: read.kinds?.length ? read.kinds.join(",") : undefined,
          all: read.all ? true : undefined,
          label: read.label,
        },
        { signal },
      ),
    staleTime: 45_000,
  })

/** Where each object of the project belongs; Other resources carry their printer columns. */
export const placementQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "objects", "placement"],
    queryFn: async ({ signal }) => await zeabur.getProjectPlacement(project, { signal }),
    staleTime: 45_000,
  })

/** How the cluster describes a kind: it changes only when the cluster or the kind's operator is
 * upgraded. */
export const kindSchemaQuery = (apiVersion: string, kind: string) => {
  const [version = "", group = "core"] = apiVersion.split("/").toReversed()
  return queryOptions({
    queryKey: ["kind-schema", apiVersion, kind],
    queryFn: async ({ signal }) => await zeabur.getKindSchema(group, version, kind, { signal }),
    staleTime: Number.POSITIVE_INFINITY,
    retry: false,
  })
}

/** The kinds the person may create in the project, and the cluster-scoped ones Create refuses. */
export const creatableQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "creatable"],
    queryFn: async ({ signal }) => await zeabur.listCreatable(project, { signal }),
    staleTime: 5 * 60_000,
  })

/** An empty group is the core group. */
export interface ObjectAddress {
  group: string
  version: string
  resource: string
  name: string
}

interface PollOptions {
  poll?: boolean
}

export const objectQuery = (
  project: string,
  address: ObjectAddress,
  { poll = false }: PollOptions = {},
) =>
  queryOptions({
    queryKey: ["project", project, "object", address],
    queryFn: async ({ signal }) =>
      await zeabur.getObject(
        project,
        address.group || "core",
        address.version,
        address.resource,
        address.name,
        { signal },
      ),
    staleTime: 0,
    refetchInterval: poll ? POLL : false,
  })
