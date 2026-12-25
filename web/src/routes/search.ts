import * as z from "zod/mini"

import type { RowSort, RowType } from "@/model/service-rows"
import { requestClasses, slowerThan, type RequestSearch } from "@/model/request-log"
import { ranges, splits, type Range, type Split } from "@/model/usage"

/** A service's tabs, in their order. */
export const serviceTabs = [
  "overview",
  "logs",
  "deployments",
  "usage",
  "networking",
  "variables",
  "files",
  "settings",
] as const
export type ServiceTab = (typeof serviceTabs)[number]

/** Views for people who know Kubernetes, each a second view of a tab, in `?mode=`. */
export const serviceModes = { events: "deployments", yaml: "settings" } as const
export type ServiceMode = keyof typeof serviceModes
const modes = Object.keys(serviceModes) as ServiceMode[]

/** The parts of Settings, each an anchor. */
const settingsParts = [
  "display-name",
  "build",
  "images",
  "updates",
  "schedule",
  "storage",
  "compute",
  "health-checks",
  "security",
  "tasks",
] as const
export type SettingsPart = (typeof settingsParts)[number]

/** The parts a pending edit can belong to. */
export type DraftPart = "variables" | "networking" | SettingsPart

/** A place on a service's page: a tab, a view, or a part of Settings. */
export type ServicePlace = ServiceTab | ServiceMode | SettingsPart

/** Where a place is: the tab, its view, and the part of Settings (the hash). */
export function servicePlace(place?: ServicePlace): {
  tab?: ServiceTab
  mode?: ServiceMode
  hash?: SettingsPart
} {
  switch (place) {
    case undefined:
    case "overview":
      return {}
    case "events":
    case "yaml":
      return { tab: serviceModes[place], mode: place }
    case "display-name":
    case "build":
    case "images":
    case "updates":
    case "schedule":
    case "storage":
    case "compute":
    case "health-checks":
    case "security":
    case "tasks":
      return { tab: "settings", hash: place }
    default:
      return { tab: place }
  }
}

// An unknown or empty value reads as absent. No search param makes a page fail.
const text = z.catch(z.optional(z.string().check(z.minLength(1))), undefined)
const choice = <const T extends readonly string[]>(values: T) =>
  z.catch(z.optional(z.enum(values)), undefined)
const flag = z.catch(
  z.optional(
    z.pipe(
      z.union([z.boolean(), z.literal(["true", "false"])]),
      z.transform((value) => value === true || value === "true"),
    ),
  ),
  undefined,
)

const instant = z.iso.datetime()

/** What Files shows of a replica. */
interface FilesSearch {
  /** The container whose files or logs show; the replica's first when absent. */
  container?: string
  /** The open folder; where the program starts when absent. */
  path?: string
  /** The name of the open file in `path`. */
  file?: string
}

/** On Logs: the service's requests, or with `request` what the service wrote around one. */
interface ServiceSearch extends FilesSearch, RequestSearch {
  /** Overview when absent. */
  tab?: ServiceTab
  /** The tab's own view when absent. */
  mode?: ServiceMode
  pod?: string
  /** Logs of the run before the pod's last restart, or of the one now; the run with the error when
   * absent. */
  previous?: boolean
  /** `1h` when absent. */
  range?: Range
  /** Per replica when absent. */
  split?: Split
  /** Networking's page of one domain; `*` is an Ingress's rules for any host. */
  domain?: string
  /** The route that serves it, where more than one does. */
  route?: string
}

const openFile = ({ container, path, file }: FilesSearch): FilesSearch =>
  path?.startsWith("/") ? { container, path, file } : { container }

const openDomain = ({ domain, route }: Pick<ServiceSearch, "domain" | "route">) =>
  domain ? { domain, route } : undefined

export const serviceSearch = z.pipe(
  z.object({
    tab: choice(serviceTabs),
    mode: choice(modes),
    pod: text,
    previous: flag,
    range: choice(ranges),
    split: choice(splits),
    container: text,
    path: text,
    file: text,
    domain: text,
    route: text,
    source: choice(["requests"]),
    status: choice(requestClasses),
    search: text,
    slowerThan: z.catch(z.optional(z.literal(slowerThan)), undefined),
    from: z.catch(z.optional(instant), undefined),
    to: z.catch(z.optional(instant), undefined),
    request: z.catch(
      z.optional(
        z.object({
          startedAt: instant,
          endedAt: instant,
          status: z.optional(z.number()),
          method: z.string(),
          path: z.string(),
        }),
      ),
      undefined,
    ),
  }),
  z.transform(
    ({
      tab,
      mode,
      pod,
      previous,
      container,
      path,
      file,
      range,
      split,
      domain,
      route,
      ...list
    }): ServiceSearch => ({
      ...(tab === "logs" ? list : undefined),
      tab: tab === "overview" ? undefined : tab,
      mode: mode && tab === serviceModes[mode] ? mode : undefined,
      pod,
      previous: tab === "logs" ? previous : undefined,
      container: tab === "logs" ? container : undefined,
      range,
      split,
      ...(tab === "files" ? openFile({ container, path, file }) : undefined),
      ...(tab === "networking" ? openDomain({ domain, route }) : undefined),
    }),
  ),
)

/** The search of a project's data page: Disks when `tab` is absent. */
export const dataSearch = z.pipe(
  z.object({ tab: choice(["disks", "backups"]) }),
  z.transform(({ tab }): { tab?: "backups" } => ({
    tab: tab === "backups" ? tab : undefined,
  })),
)

/** A database's tabs, in their order. */
export const databaseTabs = ["overview", "logs", "files", "backups", "events", "settings"] as const
export type DatabaseTab = (typeof databaseTabs)[number]

/** The search of a database's or an object store's page. */
interface StoreSearch<Tab> {
  /** Overview when absent. */
  tab?: Tab
  /** Settings' YAML view; only with Settings. */
  mode?: "yaml"
  pod?: string
  /** Logs of the run before the pod's last restart, or of the one now; the run with the error when
   * absent. */
  previous?: boolean
}

/** The tabs that show one replica. */
const keepsPod = (tab: string | undefined) => tab === "logs" || tab === "events" || tab === "files"

const storeFields = <Tab extends string>(
  tab: Tab | undefined,
  mode: "yaml" | undefined,
  pod: string | undefined,
  previous: boolean | undefined,
): StoreSearch<Tab> => ({
  tab: tab === "overview" ? undefined : tab,
  mode: tab === "settings" ? mode : undefined,
  pod: keepsPod(tab) ? pod : undefined,
  previous: tab === "logs" ? previous : undefined,
})

export const databaseSearch = z.pipe(
  z.object({
    tab: choice(databaseTabs),
    mode: choice(["yaml"]),
    pod: text,
    previous: flag,
    container: text,
    path: text,
    file: text,
  }),
  z.transform(({ tab, mode, pod, previous, ...files }): StoreSearch<DatabaseTab> & FilesSearch => ({
    ...storeFields(tab, mode, pod, previous),
    ...(tab === "files" ? openFile(files) : undefined),
  })),
)

export const objectStorageTabs = ["overview", "files", "logs", "events", "settings"] as const
export type ObjectStorageTab = (typeof objectStorageTabs)[number]

/** The search of an object store's page: Files adds the bucket and the folder open in it. */
interface ObjectStorageSearch extends StoreSearch<ObjectStorageTab> {
  /** The bucket's S3 name; the first bucket when absent. */
  bucket?: string
  /** The folder open in it, ending in `/`; the bucket's top when absent. */
  prefix?: string
  /** The name of the object open in it. */
  file?: string
}

export const objectStorageSearch = z.pipe(
  z.object({
    tab: choice(objectStorageTabs),
    mode: choice(["yaml"]),
    pod: text,
    previous: flag,
    bucket: text,
    prefix: text,
    file: text,
  }),
  z.transform(({ tab, mode, pod, previous, bucket, prefix, file }): ObjectStorageSearch => ({
    ...storeFields(tab, mode, pod, previous),
    bucket: tab === "files" ? bucket : undefined,
    prefix: tab === "files" && prefix?.endsWith("/") ? prefix : undefined,
    file: tab === "files" ? file : undefined,
  })),
)

export const objectsSearch = z.object({
  q: text,
  /** `group/version/resource/name` of the open object. */
  object: text,
  /** Opens the object on its YAML. */
  view: z.catch(z.optional(z.literal("yaml")), undefined),
  generated: flag,
  empty: flag,
})

/** `service` is `Kind/name` of the one whose changes are listed. */
export const changesSearch = z.object({ service: text })

/** `service` is `Kind/name` of the one whose suggestions are listed. */
export const suggestionsSearch = z.object({ service: text })

/** Cluster → GitHub: what GitHub sends back at the end of its manifest flow, and the project
 * whose Git form led here. */
export const gitHubAppSearch = z.object({
  code: text,
  state: text,
  project: text,
})

export const gitHubAppContinueSearch = z.object({ state: text })

/** Cluster → Events. The server filters, so each of these is part of what it is asked. */
export const clusterEventsSearch = z.object({
  /** Absent: warnings only. */
  type: choice(["all"]),
  namespace: text,
  /** The events of servers, in place of a project's. */
  kind: choice(["Node"]),
  q: text,
})
export type ClusterEventsSearch = z.output<typeof clusterEventsSearch>

/** Cluster → Disks: the search, and the disks of one server or those nothing uses. */
export const clusterDisksSearch = z.object({ q: text, server: text, unused: choice(["1"]) })
export type ClusterDisksSearch = z.output<typeof clusterDisksSearch>

/** Cluster → Components: the search, and the component whose details are open. */
export const componentsSearch = z.object({ q: text })

const projectOrders = ["changed", "memory", "cpu", "name"] as const

/** The projects list. */
export const projectsSearch = z.object({
  q: text,
  /** Absent: the projects that need a look first. */
  sort: choice(projectOrders),
})
export type ProjectsSearch = z.output<typeof projectsSearch>

const statusFilters = ["attention", "healthy"] as const
const typeFilters = ["domain", "internal", "data", "jobs"] as const satisfies readonly RowType[]
const sortKeys = [
  "name",
  "status",
  "domain",
  "restarts",
  "cpu",
  "memory",
] as const satisfies readonly RowSort[]
const projectViews = ["map", "list"] as const
export type ProjectView = (typeof projectViews)[number]

export const projectSearch = z.object({
  /** The one last chosen when absent; a list for a project too big to draw. */
  view: choice(projectViews),
  /** `Kind/name` of the service in the quick look. */
  service: text,
  /** Absent: warnings only. */
  events: choice(["all"]),
  q: text,
  status: choice(statusFilters),
  type: choice(typeFilters),
  sort: choice(sortKeys),
  desc: flag,
})
export type ProjectSearch = z.output<typeof projectSearch>

/** The search of a page with a service's tabs once `next` is open: the pod stays on the tabs that
 * show one. */
export const tabSearch =
  <Tab extends string>(next: Tab) =>
  (previous: { pod?: string }) => ({
    tab: next === "overview" ? undefined : next,
    pod: keepsPod(next) ? previous.pod : undefined,
  })

export const modeSearch =
  (mode?: ServiceMode) =>
  <S extends object>(previous: S) => ({
    ...previous,
    mode: mode === "yaml" ? ("yaml" as const) : undefined,
  })

export const podSearch =
  (pod?: string) =>
  <S extends { pod?: string }>(search: S) => ({
    ...search,
    pod: pod || undefined,
    previous: undefined,
    container: undefined,
  })

export const previousSearch =
  (on?: boolean) =>
  <S extends object>(search: S) => ({ ...search, previous: on })
