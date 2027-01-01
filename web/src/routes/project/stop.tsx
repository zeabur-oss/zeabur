import { useQuery } from "@tanstack/react-query"

import { reading, type Reading, type Schemas } from "@/api/client"
import { databasesQuery, objectStorageQuery } from "@/api/queries/databases"
import { projectQuery } from "@/api/queries/projects"
import { scalingQuery } from "@/api/queries/usage"
import { AdoptButton } from "@/components/adopt"
import { GateTip, useGates } from "@/components/gate"
import { bounded } from "@/components/plan/groups"
import { usePlanner } from "@/components/plan/planner"
import { refusedAmong, resourceName } from "@/components/refused"
import { SettingsGroup } from "@/components/setting-rows"
import { useT, type Translate } from "@/i18n"
import { isNotInstalled } from "@/lib/status"
import { pausingOf } from "@/model/project"
import { losesDisks } from "@/model/replace-effects"
import { rulesUnread } from "@/model/scaling"
import { pauseKinds } from "@/model/refused-places"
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

/** What of a list did not read. A component that isn't installed has nothing to read. */
function missingOf<T>(
  read: Reading<T>,
  name: string,
  errors: (data: T) => (Schemas.Status | null | undefined)[],
  nameOf: (error: Schemas.Status) => string = () => name,
): string[] {
  if (read.state !== "known") return read.state === "failed" ? [name] : []
  return errors(read.data).flatMap((e) => (e && !isNotInstalled(e) ? [nameOf(e)] : []))
}

/** Pause also names what keeps running. A database's backup permissions do not affect that list. */
function usePause(project: string) {
  const t = useT()
  const workloads = reading(useQuery(projectQuery(project)))
  const databases = reading(useQuery(databasesQuery(project)))
  const objects = reading(useQuery(objectStorageQuery(project)))
  const scaling = useQuery(scalingQuery(project))
  const rules = reading(scaling)
  const missing = [
    ...missingOf(
      workloads,
      t("projectSettings.unreadServices"),
      (d) => refusedAmong(d.errors, pauseKinds),
      (e) => resourceName(t, e),
    ),
    ...missingOf(databases, t("projectSettings.unreadDatabases"), (d) =>
      d.operators.map((o) => o.error),
    ),
    ...missingOf(objects, t("projectSettings.unreadStores"), (d) => [d.error]),
    ...(rulesUnread(rules) ? [t("projectSettings.unreadScaling")] : []),
  ]
  const stores =
    databases.state === "known" && objects.state === "known"
      ? [...databases.data.items, ...objects.data.items].map((s) => s.name)
      : undefined
  const view = workloads.state === "known" ? workloads.data : undefined
  const pausing = (read: typeof rules) =>
    view && stores && read.state === "known" && !rulesUnread(read)
      ? { ...pausingOf(view.services, read.data), stores, domains: view.routes.length > 0 }
      : undefined
  return {
    missing: [...new Set(missing)],
    pausing: missing.length === 0 ? pausing(rules) : undefined,
    /** A rule made since would start the services again. */
    refresh: async () => pausing(reading(await scaling.refetch())),
    checking: scaling.isFetching,
  }
}
type Pausing = NonNullable<ReturnType<typeof usePause>["pausing"]>

function pauseHint(t: Translate, missing: string[], pausing?: Pausing) {
  if (missing.length) return t("projectSettings.pauseUnread", t("common.list", missing))
  if (!pausing || pausing.pausable.length) return t("projectSettings.pauseAllHint")
  return pausing.scaled.length
    ? t("pauseAll.scaled", bounded(t, pausing.scaled).text)
    : t("projectSettings.nothingToPause")
}

/** The services that a pause doesn't stop, and why. */
function leftRunning(t: Translate, { scheduled, scaled, managed, others, stores }: Pausing) {
  const running = [...others, ...stores]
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
  const { missing, pausing, refresh, checking } = usePause(project)
  const planner = usePlanner(project)
  const gate = useGates(project)("scale")
  const pause = async () => {
    const now = await refresh()
    if (!now?.pausable.length) return
    planner.plan({
      title: t("projectSettings.pauseAll"),
      changes: now.pausable.map((s) => ({
        op: "scale" as const,
        workload: { kind: s.kind, name: s.name },
        replicas: 0,
      })),
      summary: {
        lines: [t(now.domains ? "pauseAll.stopsDomains" : "pauseAll.stops", now.pausable.length)],
        action: t("projectSettings.pauseAll"),
        rows: ({ dataLoss }) => [
          ...(!losesDisks(dataLoss)
            ? [{ title: t("pauseAll.settingsStay"), hint: t("pauseAll.keepsHint") }]
            : []),
          ...leftRunning(t, now),
        ],
      },
    })
  }
  return (
    <GroupRow title={t("projectSettings.pauseAll")} sub={pauseHint(t, missing, pausing)}>
      <GateTip gate={gate}>
        <Button
          variant="outline"
          size="sm"
          disabled={!pausing?.pausable.length || checking}
          onClick={pause}
        >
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
