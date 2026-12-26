import { useQuery } from "@tanstack/react-query"

import { reading } from "@/api/client"
import { databasesQuery, objectStorageQuery, projectQuery } from "@/api/queries"
import { AdoptButton } from "@/components/adopt"
import { GateTip, useGates } from "@/components/gate"
import { bounded } from "@/components/plan/groups"
import { usePlanner } from "@/components/plan/planner"
import { refusedAmong, resourceName } from "@/components/refused"
import { SettingsGroup } from "@/components/setting-rows"
import { useT } from "@/i18n"
import { isNotInstalled } from "@/lib/status"
import { pausingOf } from "@/model/project"
import { pauseKinds } from "@/routes/project/data"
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

/** Pause also names what keeps running. A database's backup permissions do not affect that list. */
function usePause(project: string) {
  const t = useT()
  const workloads = reading(useQuery(projectQuery(project)))
  const databases = reading(useQuery(databasesQuery(project)))
  const objects = reading(useQuery(objectStorageQuery(project)))
  const view = workloads.state === "known" ? workloads.data : undefined
  const missing = refusedAmong(view?.errors ?? [], pauseKinds).map(resourceName)
  if (workloads.state === "failed") missing.push(t("project.services"))
  if (databases.state === "failed") missing.push(t("db.title"))
  if (objects.state === "failed") missing.push(t("s3.title"))
  if (databases.state === "known")
    for (const { error } of databases.data.operators)
      if (error && !isNotInstalled(error)) missing.push(resourceName(error) || t("db.title"))
  if (objects.state === "known" && objects.data.error && !isNotInstalled(objects.data.error))
    missing.push(resourceName(objects.data.error) || t("s3.title"))
  const stores =
    databases.state === "known" && objects.state === "known"
      ? [...databases.data.items, ...objects.data.items].map((s) => s.name)
      : undefined
  return { view, stores, missing }
}

function PauseRow({ project }: { project: string }) {
  const t = useT()
  const { view, stores, missing } = usePause(project)
  const planner = usePlanner(project)
  const gate = useGates(project)("scale")
  const { pausable, scheduled, managed, others } = pausingOf(view?.services ?? [])
  const running = [...others, ...(stores ?? [])]
  const names = (list: string[]) => bounded(t, list).text
  const pause = () =>
    planner.plan({
      title: t("projectSettings.pauseAll"),
      changes: pausable.map((s) => ({
        op: "scale" as const,
        workload: { kind: s.kind, name: s.name },
        replicas: 0,
      })),
      summary: {
        lines: [
          t(view?.routes.length ? "pauseAll.stopsDomains" : "pauseAll.stops", pausable.length),
        ],
        action: t("projectSettings.pauseAll"),
        rows: ({ dataLoss }) => [
          ...(dataLoss.length === 0
            ? [{ title: t("pauseAll.keeps"), hint: t("pauseAll.keepsHint") }]
            : []),
          ...(scheduled.length > 0
            ? [
                {
                  title: t("pauseAll.scheduled", names(scheduled), scheduled.length),
                  hint: t("pauseAll.scheduledHint"),
                },
              ]
            : []),
          ...managed.map(({ tool, names: list }) => ({
            title: t("pauseAll.managed", names(list)),
            hint: t("pauseAll.managedHint", tool),
          })),
          ...(running.length > 0
            ? [
                {
                  title: t("pauseAll.others", names(running), running.length),
                  hint: t("pauseAll.othersHint"),
                },
              ]
            : []),
        ],
      },
    })
  return (
    <GroupRow
      title={t("projectSettings.pauseAll")}
      sub={
        missing.length
          ? t("projectSettings.pauseUnread", t("common.list", missing))
          : t(
              view && !pausable.length
                ? "projectSettings.nothingToPause"
                : "projectSettings.pauseAllHint",
            )
      }
    >
      <GateTip gate={gate}>
        <Button
          variant="outline"
          size="sm"
          disabled={!stores || missing.length > 0 || pausable.length === 0}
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
