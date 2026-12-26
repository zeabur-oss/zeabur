import { useQuery } from "@tanstack/react-query"

import { reading, type Reading } from "@/api/client"
import { databasesQuery, objectStorageQuery, projectQuery, scalingQuery } from "@/api/queries"
import { AdoptButton } from "@/components/adopt"
import { GateTip, useGates } from "@/components/gate"
import { bounded } from "@/components/plan/groups"
import { usePlanner } from "@/components/plan/planner"
import { SettingsGroup } from "@/components/setting-rows"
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
function useStores(project: string): Reading<string[]> {
  const databases = reading(useQuery(databasesQuery(project)))
  const objects = reading(useQuery(objectStorageQuery(project)))
  if (databases.state === "failed") return databases
  if (objects.state === "failed") return objects
  if (databases.state === "loading" || objects.state === "loading") return { state: "loading" }
  return {
    state: "known",
    data: [...databases.data.items, ...objects.data.items].map((s) => s.name),
    stale: databases.stale || objects.stale,
  }
}

/** What pausing every service does, once its services, databases and scaling rules are read. */
function usePausing(project: string) {
  const view = useQuery(projectQuery(project)).data
  const stores = useStores(project)
  const rules = reading(useQuery(scalingQuery(project)))
  const unread = rulesUnread(rules)
  const { others, ...rest } = pausingOf(
    view?.services ?? [],
    rules.state === "known" ? rules.data : undefined,
  )
  return {
    ...rest,
    running: [...others, ...(stores.state === "known" ? stores.data : [])],
    domains: !!view?.routes.length,
    none: !!view && rest.pausable.length === 0,
    storesFailed: stores.state === "failed",
    rulesUnread: unread,
    ready:
      stores.state === "known" && rules.state === "known" && !unread && rest.pausable.length > 0,
  }
}
type Pausing = ReturnType<typeof usePausing>

const pauseHint = (t: Translate, pausing: Pausing) => {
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
  const pausing = usePausing(project)
  const planner = usePlanner(project)
  const gate = useGates(project)("scale")
  const { pausable, domains } = pausing
  const pause = () =>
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
  return (
    <GroupRow title={t("projectSettings.pauseAll")} sub={pauseHint(t, pausing)}>
      <GateTip gate={gate}>
        <Button variant="outline" size="sm" disabled={!pausing.ready} onClick={pause}>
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
