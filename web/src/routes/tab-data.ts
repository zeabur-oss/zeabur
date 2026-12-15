// Keep the shared cache and polling intervals. Only the observer sees the selected data.
import { useQuery } from "@tanstack/react-query"
import type { Schemas } from "@/api/client"
import {
  buildsQuery,
  configMapsQuery,
  creatableQuery,
  databasesQuery,
  namespaceQuery,
  objectsQuery,
  objectStorageQuery,
  projectAlertsQuery,
  projectGatewaysQuery,
  projectQuery,
  recommendationsQuery,
  terminalAccessQuery,
  usageQuery,
} from "@/api/queries"
import { databaseKind } from "@/lib/place"
import { backupKeys, type Database } from "@/model/databases"
import { workloadsOf } from "@/model/database-parts"
import { restoreKin } from "@/model/database-restore"
import { variableConfigMaps } from "@/model/env-sources"
import type { EnvRow } from "@/model/env-edit"
import { alertsFor } from "@/model/alerts"
import { builtContainers, buildDeletions, buildsOf } from "@/model/builds"
import { imageOptions, rightsOf } from "@/model/image-service"
import { ownerChain } from "@/model/owners"
import { imagePorts } from "@/model/private-address"
import { variableSourcesOf, type Service } from "@/model/service"

export function useServiceBuilds(project: string, service: Service) {
  const builds = useQuery({
    ...buildsQuery(project),
    refetchInterval: (query) => (query.state.data?.building ? 5_000 : 30_000),
    select: (data) => {
      const selected = builtContainers(service, data.builds).map((b) => b.build)
      return {
        ...data,
        builds: selected,
        runs: data.runs.filter((run) => selected.some((b) => b.name === run.build)),
      }
    },
  })
  const built = builds.data ? builtContainers(service, builds.data.builds) : []
  return { builds, built }
}

// Deleting a shared credential requires checking even builds unrelated to this service.
export const useBuildDeletions = (project: string, service: Service, services: Service[]) =>
  useQuery({ ...buildsQuery(project), select: (d) => buildDeletions(service, services, d.builds) })
    .data ?? []

export const useServicePorts = (project: string, service: Service) =>
  useQuery({ ...buildsQuery(project), select: (d) => imagePorts(service, d.builds) }).data ??
  imagePorts(service, [])
export const useHasBuild = (project: string, service: Service) =>
  useQuery({
    ...buildsQuery(project),
    select: (d) => builtContainers(service, d.builds).length > 0,
  }).data ?? false
export const usePodSecurity = (project: string) =>
  useQuery({ ...namespaceQuery(project), select: (d) => d.podSecurity }).data ?? undefined
export const useImageSecrets = (project: string) =>
  useQuery({ ...creatableQuery(project), select: (d) => imageOptions(rightsOf(d)).secrets }).data ??
  imageOptions(rightsOf(undefined)).secrets
export const useCreateServiceRight = (project: string) =>
  useQuery({ ...creatableQuery(project), select: (d) => rightsOf(d)("", "services") }).data ??
  rightsOf(undefined)("", "services")
export const useGatewayChoices = (project?: string) =>
  useQuery({
    ...projectGatewaysQuery(project ?? ""),
    enabled: project !== undefined,
    select: (d) => d.gateways,
  }).data ?? []
export const useExecRole = (project: string, enabled: boolean) =>
  useQuery({ ...terminalAccessQuery(project), enabled, select: (d) => d.yaml }).data ?? ""
export const useServiceAlerts = (project: string, service: Service) =>
  useQuery({
    ...projectAlertsQuery(project),
    select: (d) => (d.error ? [] : alertsFor(d.items, service)),
  }).data ?? []
export const useOwnerChain = (project: string, service: Service) =>
  useQuery({ ...projectQuery(project), select: (d) => ownerChain(service, d.owners ?? []) }).data ??
  ownerChain(service, [])
export const useTasks = (project: string, service: Service) =>
  useQuery({
    ...projectQuery(project),
    select: (d) =>
      d.services.filter((s) => s.kind === "CronJob" && s.schedule?.taskOf === service.name),
  }).data ?? []
export const useReadErrors = (project: string) =>
  useQuery({ ...projectQuery(project), select: (d) => d.errors }).data ?? []
export const useVariableSources = (project: string) =>
  useQuery({ ...projectQuery(project), select: (d) => variableSourcesOf(d.resources ?? []) })
    .data ?? []
export const useSecretNames = (project: string) =>
  useQuery({
    ...projectQuery(project),
    select: (d) =>
      (d.resources ?? [])
        .filter((r) => r.kind === "Secret" && !r.name.startsWith("sh.helm.release."))
        .map((r) => r.name)
        .sort(),
  }).data ?? []
export const useConfigMap = (project: string, name?: string, enabled = true) =>
  useQuery({
    ...configMapsQuery(project),
    enabled,
    select: (d) => d.items.find((c) => c.origin.name === name),
  })
export const usePageServer = (project: string) =>
  useQuery({ ...projectQuery(project), select: (d) => d.pageServer })
export function useConfigValues(project: string, service: Service, rows: EnvRow[] = []) {
  const sources = [
    ...service.containers.flatMap((c) => [...c.env, ...c.importedEnv].map((entry) => entry.source)),
    ...rows.map((r) => r.from),
  ]
  return (
    useQuery({
      ...configMapsQuery(project),
      select: (d) => variableConfigMaps(d.items, sources),
    }).data ?? variableConfigMaps([], sources)
  )
}
export const useDatabaseChoices = (project: string) =>
  useQuery({ ...databasesQuery(project), select: (d) => d.items }).data ?? []
export function useServiceUsage(project: string, service: Service) {
  const names = new Set(service.pods.map((p) => p.name))
  return useQuery({
    ...usageQuery(project),
    select: (d) => ({ ...d, pods: d.pods.filter((p) => names.has(p.pod)) }),
  })
}
export function useRecommendations(project: string, workload: Schemas.WorkloadRef) {
  const same = (w: Schemas.WorkloadRef) => w.kind === workload.kind && w.name === workload.name
  return (
    useQuery({
      ...recommendationsQuery(project),
      select: (d) =>
        d.error
          ? {}
          : {
              measured: d.measured.find((m) => same(m.workload)),
              unmeasured: d.unmeasured.find((u) => same(u.workload)),
            },
    }).data ?? {}
  )
}

export const useBuildSettings = (project: string, service: Service) =>
  useQuery({ ...buildsQuery(project), select: (d) => buildsOf(service, d.builds) }).data ??
  buildsOf(service, undefined)

export const useDatabasePage = (project: string, engine: string, name: string) =>
  useQuery({
    ...databasesQuery(project),
    select: (d) => {
      const database = d.items.find((item) => databaseKind(item) === engine && item.name === name)
      return {
        database,
        operator: database && d.operators.find((o) => o.module === database.provider),
      }
    },
  })

export const useObjectStoragePage = (project: string, name: string) =>
  useQuery({
    ...objectStorageQuery(project),
    select: (d) => ({
      store: d.items.find((s) => s.name === name),
      error: d.error,
      errors: d.errors,
    }),
  })

export const useTroubledWorkload = (project: string, database: Database) =>
  useQuery({
    ...projectQuery(project),
    select: (d) => workloadsOf(database, d).find((s) => (s.diagnoses?.length ?? 0) > 0),
  }).data

export const useBackupKeys = (
  project: string,
  database: Database,
  saved?: Record<string, string>,
) =>
  useQuery({
    ...objectsQuery(project, { kinds: ["core/secrets"] }),
    select: (d) => backupKeys(database, saved, d),
  }).data ?? backupKeys(database, saved)

export const useDatabaseNames = (project: string) =>
  useQuery({ ...databasesQuery(project), select: (d) => d.items.map((item) => item.name) }).data ??
  []

export const useRestoreCopy = (project: string, name: string) =>
  useQuery({
    ...databasesQuery(project),
    select: (d) => d.items.find((item) => item.name === name),
  }).data

export const useRestoreKin = (project: string, database: Database) =>
  useQuery({ ...databasesQuery(project), select: (d) => restoreKin(database, d.items) }).data ??
  restoreKin(database, [])
