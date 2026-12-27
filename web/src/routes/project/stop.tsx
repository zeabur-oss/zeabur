import { Card, CardRow } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"
import { useQuery } from "@tanstack/react-query"

import { reading, type Reading, type Schemas } from "@/api/client"
import { databasesQuery, objectStorageQuery, projectQuery } from "@/api/queries"
import { AdoptButton } from "@/components/adopt"
import { GateTip, useGates } from "@/components/gate"
import { bounded } from "@/components/plan/groups"
import { usePlanner } from "@/components/plan/planner"
import { refusedAmong, resourceName } from "@/components/refused"
import { useT } from "@/i18n"
import { isNotInstalled } from "@/lib/status"
import { pausingOf } from "@/model/project"
import { pauseKinds } from "@/routes/project/data"
import { Button } from "@zeabur-oss/design-system/components/button"

/** Pausing, removing and deleting the project. Each says what stops and what stays first. */
export function StopProject({ project }: { project: string }) {
  const t = useT()
  return (
    <Section title={t("projectSettings.stop")}>
      <Card>
        <PauseRow project={project} />
        <CardRow label={t("projectSettings.remove")} description={t("projectSettings.removeHint")}>
          <AdoptButton namespace={project} adopted label={t("projectSettings.removeAction")} />
        </CardRow>
        <DeleteRow project={project} />
      </Card>
    </Section>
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
  ]
  const stores =
    databases.state === "known" && objects.state === "known"
      ? [...databases.data.items, ...objects.data.items].map((s) => s.name)
      : undefined
  return {
    view: workloads.state === "known" ? workloads.data : undefined,
    stores,
    missing: [...new Set(missing)],
  }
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
    <CardRow
      label={t("projectSettings.pauseAll")}
      description={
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
          variant="secondary"
          disabled={!stores || missing.length > 0 || pausable.length === 0}
          onClick={pause}
        >
          {t("projectSettings.pause")}
        </Button>
      </GateTip>
      {planner.dialog}
    </CardRow>
  )
}

function DeleteRow({ project }: { project: string }) {
  const t = useT()
  const planner = usePlanner(project)
  return (
    <CardRow label={t("projectSettings.delete")} description={t("projectSettings.deleteHint")}>
      <Button
        variant="secondary-destructive"
        onClick={() =>
          planner.plan({
            title: t("title.deleteProject", project),
            changes: [{ op: "deleteProject" }],
          })
        }
      >
        {t("projectSettings.deleteAction")}
      </Button>
      {planner.dialog}
    </CardRow>
  )
}
