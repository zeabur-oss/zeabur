import { useQuery } from "@tanstack/react-query"

import { databasesQuery, objectStorageQuery, projectQuery } from "@/api/queries"
import { AdoptButton } from "@/components/adopt"
import { GateTip, useGates } from "@/components/gate"
import { bounded } from "@/components/plan/groups"
import { usePlanner } from "@/components/plan/planner"
import { SettingsGroup } from "@/components/setting-rows"
import { useT } from "@/i18n"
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

/** The names of the project's databases and object storage, and if they are still being read. */
function useStores(project: string) {
  const databases = useQuery(databasesQuery(project))
  const objects = useQuery(objectStorageQuery(project))
  return {
    names: [...(databases.data?.items ?? []), ...(objects.data?.items ?? [])].map((s) => s.name),
    reading: databases.isPending || objects.isPending,
  }
}

function PauseRow({ project }: { project: string }) {
  const t = useT()
  const view = useQuery(projectQuery(project)).data
  const stores = useStores(project)
  const planner = usePlanner(project)
  const gate = useGates(project)("scale")
  const { pausable, scheduled, managed, others } = pausingOf(view?.services ?? [])
  const running = [...others, ...stores.names]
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
        view && pausable.length === 0
          ? t("projectSettings.nothingToPause")
          : t("projectSettings.pauseAllHint")
      }
    >
      <GateTip gate={gate}>
        <Button
          variant="outline"
          size="sm"
          disabled={stores.reading || pausable.length === 0}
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
