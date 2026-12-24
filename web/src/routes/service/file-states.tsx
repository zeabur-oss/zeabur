// The files that cannot be listed: refused, without `tar`, or of a replica that does not run.
import { useQuery } from "@tanstack/react-query"
import type { ReactNode } from "react"
import CubeIcon from "~icons/ph/cube"

import type { Problem as ProblemBody } from "@/api/client"
import type { Place } from "@/api/files"
import { debugQuery, terminalAccessQuery } from "@/api/queries"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { permission, Refused } from "@/components/refused"
import { YamlBlock } from "@/components/yaml"
import { useT } from "@/i18n"
import { sourceOf, type Files, type Mount, type Source } from "@/routes/service/file-paths"
import { MountTable } from "@/routes/service/file-tables"
import { Button } from "@zeabur-oss/design-system/components/button"

export function RefusedFiles({ project, problem }: { project: string; problem: ProblemBody }) {
  const t = useT()
  const exec = problem.denied?.resource === "pods/exec"
  const access = useQuery({ ...terminalAccessQuery(project), enabled: exec })
  return (
    <Refused refusal={problem} what={t("files.refusedWhat")}>
      {exec ? (
        <>
          <p className="type-body text-secondary">{t("files.refusedRbac")}</p>
          <YamlBlock yaml={access.data?.yaml ?? ""} label={t("files.roleLabel")} />
        </>
      ) : null}
    </Refused>
  )
}

export function Notice({
  title,
  children,
  action,
}: {
  title: string
  children?: ReactNode
  action?: ReactNode
}) {
  return (
    <div className="flex flex-wrap items-center gap-3 px-4 py-4">
      <div className="flex min-w-0 flex-1 basis-60 flex-col gap-1 type-body text-secondary">
        <p className="font-medium text-main">{title}</p>
        {children}
      </div>
      {action}
    </div>
  )
}

/** A replica that does not run: the ConfigMaps and Secrets it mounts still open. */
export function Stopped({
  files,
  replica,
  running,
  onEdit,
}: {
  files: Files
  /** What to call the replica; nothing when the service has only this one. */
  replica?: string
  /** Shows a replica that runs. */
  running?: { name: string; open: () => void }
  onEdit: (source: Source) => void
}) {
  const t = useT()
  const mounts = files.mounts.filter((m) => sourceOf(m) !== undefined)
  const title = replica ? t("files.stoppedTitle", replica) : t("files.stoppedOnly")
  const reason = files.reader.reason
  return (
    <>
      <Notice
        title={reason ? t("files.stoppedWhy", title, reason) : title}
        action={
          running ? (
            <Button variant="outline" size="sm" onClick={running.open}>
              {t("files.seeReplica", running.name)}
            </Button>
          ) : undefined
        }
      >
        <p>{t(mounts.length > 0 ? "files.stoppedSources" : "files.stoppedBody")}</p>
      </Notice>
      {mounts.length > 0 ? (
        <MountTable
          mounts={mounts}
          onOpen={(mount) => {
            const source = sourceOf(mount)
            return source ? () => onEdit(source) : undefined
          }}
        />
      ) : null}
    </>
  )
}

/** The image has no tar: its volumes can be read through a debug container that mounts them. */
export function NoTools({
  place,
  files,
  waiting,
  onWaiting,
  onEdit,
}: {
  place: Place
  files: Files
  waiting: boolean
  onWaiting: () => void
  onEdit: (source: Source) => void
}) {
  const t = useT()
  const mounts = files.mounts.filter((m) => m.kind !== "image")
  const editorOf = (mount: Mount) => {
    const source = sourceOf(mount)
    return source ? () => onEdit(source) : undefined
  }
  return (
    <>
      <Notice title={t("files.noToolsTitle")}>
        <p>{t("files.noToolsBody")}</p>
        <DebugOffer place={place} files={files} waiting={waiting} onWaiting={onWaiting} />
      </Notice>
      {mounts.length > 0 ? <MountTable mounts={mounts} onOpen={editorOf} /> : null}
    </>
  )
}

function DebugOffer({
  place,
  files,
  waiting,
  onWaiting,
}: {
  place: Place
  files: Files
  waiting: boolean
  onWaiting: () => void
}) {
  const t = useT()
  const debug = useQuery({
    ...debugQuery(place.project, place.pod, place.container),
    enabled: waiting,
    refetchInterval: (q) => (waiting && !q.state.data?.problem ? 1500 : false),
  })
  const { plan, dialog } = usePlanner(place.project, onWaiting, true)
  const problem = waiting ? (debug.data?.problem ?? undefined) : undefined
  if (files.reader.canAddDebugContainer === false)
    return (
      <Refused
        refusal="hint"
        what={t("files.addDebugWhat")}
        missing={[permission("patch", "pods/ephemeralcontainers")]}
        line
      />
    )
  if (waiting && !problem) return <output>{t("files.debugStarting")}</output>
  const start = () =>
    plan({
      title: t("files.addDebug"),
      changes: [{ op: "debugContainer", pod: place.pod, container: place.container }],
      quiet: true,
    })
  return (
    <>
      {problem ? <Problem problem={problem} /> : null}
      <p>{t("files.addDebugBody")}</p>
      <div className="pt-2">
        <Button variant="outline" size="sm" onClick={start}>
          <CubeIcon aria-hidden="true" data-icon="inline-start" />
          {t("files.addDebug")}
        </Button>
      </div>
      {dialog}
    </>
  )
}
