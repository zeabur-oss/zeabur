import { useQuery } from "@tanstack/react-query"

import { reading, type Reading, type Schemas } from "@/api/client"
import { databasesQuery, objectStorageQuery, projectQuery, scalingQuery } from "@/api/queries"
import { AdoptButton } from "@/components/adopt"
import { GateTip, useGates } from "@/components/gate"
import { bounded } from "@/components/plan/groups"
import { usePlanner } from "@/components/plan/planner"
import { SettingsGroup } from "@/components/setting-rows"
import { UnreadKinds } from "@/components/refused"
import { isNotInstalled, resourceOf } from "@/lib/status"
import { useT, type Translate } from "@/i18n"
import { rulesUnread } from "@/model/scaling"
import { pausingOf } from "@/model/project"
import { GroupRow } from "@/components/group"
import { Button } from "@zeabur-oss/design-system/components/button"

/** Pausing, removing and deleting the project. Each says what stops and what stays first. */
export function StopProject({ project }: { project: string }) {
  const t = useT()
  return (
    <SettingsGroup title={t("projectSettings.stop")}>
      <PauseRow project={project} />
      <GroupRow title={t("projectSettings.remove")} sub={t("projectSettings.removeHint")}>
        <AdoptButton namespace={project} adopted label={t("projectSettings.removeAction")} />
      </GroupRow>
      <DeleteRow project={project} />
    </SettingsGroup>
  )
}

/** The names of the project's databases and object storage, once both are read. */
function useStores(project: string): Reading<{ names: string[]; errors: Schemas.Status[] }> {
  const databases = reading(useQuery(databasesQuery(project)))
  const objects = reading(useQuery(objectStorageQuery(project)))
  if (databases.state === "failed") return databases
  if (objects.state === "failed") return objects
  if (databases.state === "loading" || objects.state === "loading") return { state: "loading" }
  const providers = [objects.data.error, ...databases.data.operators.map((o) => o.error)]
  return {
    state: "known",
    data: {
      names: [...databases.data.items, ...objects.data.items].map((s) => s.name),
      errors: [
        ...databases.data.errors,
        ...objects.data.errors,
        ...providers.filter((e): e is Schemas.Status => !!e && !isNotInstalled(e)),
      ],
    },
    stale: databases.stale || objects.stale,
  }
}

/** What pausing every service does, once its services, databases and scaling rules are read. */
function usePausing(project: string) {
  const view = useQuery(projectQuery(project))
  const stores = useStores(project)
  const scaling = useQuery(scalingQuery(project))
  const { names, errors: missing } =
    stores.state === "known" ? stores.data : { names: [], errors: [] }
  const errors = [
    ...(view.data?.errors ?? []).filter((e) =>
      ["deployments.apps", "statefulsets.apps", "daemonsets.apps", "cronjobs.batch"].includes(
        resourceOf(e),
      ),
    ),
    ...missing,
  ]
  const storesFailed = stores.state === "known" ? stores.stale : stores.state === "failed"
  const inventory = view.isSuccess && stores.state === "known" && !storesFailed && !errors.length
  const selection = (rules: Reading<Schemas.ProjectScaling>) => {
    const { others, ...rest } = pausingOf(
      view.data?.services ?? [],
      rules.state === "known" ? rules.data : undefined,
    )
    const unread = rulesUnread(rules)
    const complete = inventory && rules.state === "known" && !unread
    return {
      ...rest,
      running: [...others, ...names],
      domains: !!view.data?.routes.length,
      none: complete && rest.pausable.length === 0,
      storesFailed,
      viewFailed: view.isError,
      errors,
      rulesUnread: unread,
      ready: complete && rest.pausable.length > 0,
    }
  }
  return {
    current: selection(reading(scaling)),
    refresh: async () => selection(reading(await scaling.refetch())),
    checking: scaling.isFetching,
  }
}
type Pausing = ReturnType<typeof usePausing>["current"]

const pauseHint = (t: Translate, pausing: Pausing) => {
  if (pausing.errors.length) return <UnreadKinds errors={pausing.errors} />
  if (pausing.viewFailed) return t("clusterUsage.servicesUnreadable")
  if (pausing.rulesUnread) return t("pauseAll.rulesUnread")
  if (pausing.none)
    return pausing.scaled.length > 0
      ? t("pauseAll.scaled", bounded(t, pausing.scaled).text)
      : t("projectSettings.nothingToPause")
  return t(pausing.storesFailed ? "projectSettings.pauseUnread" : "projectSettings.pauseAllHint")
}

/** The services that a pause doesn't stop, and why. */
function leftRunning(t: Translate, { scheduled, scaled, managed, running }: Pausing) {
  const names = (list: string[]) => bounded(t, list).text
  const row = (list: string[], title: string, hint: string) =>
    list.length > 0 ? [{ title, hint }] : []
  return [
    ...row(
      scheduled,
      t("pauseAll.scheduled", names(scheduled), scheduled.length),
      t("pauseAll.scheduledHint"),
    ),
    ...row(scaled, t("pauseAll.managed", names(scaled)), t("scaling.automatic")),
    ...managed.map(({ tool, names: list }) => ({
      title: t("pauseAll.managed", names(list)),
      hint: t("pauseAll.managedHint", tool),
    })),
    ...row(running, t("pauseAll.others", names(running), running.length), t("pauseAll.othersHint")),
  ]
}

function PauseRow({ project }: { project: string }) {
  const t = useT()
  const { current, refresh, checking } = usePausing(project)
  const planner = usePlanner(project)
  const gate = useGates(project)("scale")
  const pause = async () => {
    const pausing = await refresh()
    if (!pausing.ready) return
    const { pausable, domains } = pausing
    planner.plan({
      title: t("projectSettings.pauseAll"),
      changes: pausable.map((s) => ({
        op: "scale" as const,
        workload: { kind: s.kind, name: s.name },
        replicas: 0,
      })),
      summary: {
        lines: [t(domains ? "pauseAll.stopsDomains" : "pauseAll.stops", pausable.length)],
        action: t("projectSettings.pauseAll"),
        rows: ({ dataLoss }) => [
          ...(dataLoss.length === 0
            ? [{ title: t("pauseAll.keeps"), hint: t("pauseAll.keepsHint") }]
            : []),
          ...leftRunning(t, pausing),
        ],
      },
    })
  }
  return (
    <GroupRow title={t("projectSettings.pauseAll")} sub={pauseHint(t, current)}>
      <GateTip gate={gate}>
        <Button variant="outline" size="sm" disabled={!current.ready || checking} onClick={pause}>
          {t("projectSettings.pause")}
        </Button>
      </GateTip>
      {planner.dialog}
    </GroupRow>
  )
}

function DeleteRow({ project }: { project: string }) {
  const t = useT()
  const planner = usePlanner(project)
  return (
    <GroupRow title={t("projectSettings.delete")} sub={t("projectSettings.deleteHint")}>
      <Button
        variant="outline"
        size="sm"
        onClick={() =>
          planner.plan({
            title: t("title.deleteProject", project),
            changes: [{ op: "deleteProject" }],
          })
        }
      >
        <span className="text-destructive">{t("projectSettings.deleteAction")}</span>
      </Button>
      {planner.dialog}
    </GroupRow>
  )
}
