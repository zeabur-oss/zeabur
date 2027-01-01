// Files that cannot be listed: refused, without `tar`, or of a replica that does not run.
import { useQuery } from "@tanstack/react-query"
import type { ReactNode } from "react"
import CubeIcon from "~icons/ph/cube"

import type { Problem as ProblemBody } from "@/api/client"
import type { ContainerPlace } from "@/api/files"
import { debugQuery, terminalAccessQuery } from "@/api/queries/pods"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { permission, Refused } from "@/components/refused"
import { YamlBlock } from "@/components/yaml"
import { useT } from "@/i18n"
import { sourceOf, type Files, type Mount, type Source } from "@/components/pod-files/file-paths"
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

/** In place of the files: what is wrong, and the ConfigMaps and Secrets that open all the same. */
export function Unread({
  title,
  body,
  mounts,
  running,
  children,
  onEdit,
}: {
  title: string
  body: string
  mounts: Mount[]
  /** Shows a replica that runs. */
  running?: { name: string; open: () => void }
  children?: ReactNode
  onEdit: (source: Source) => void
}) {
  const t = useT()
  const sources = mounts.flatMap((m) => sourceOf(m) ?? [])
  const source = sources.find((s) => s.kind === "ConfigMap") ?? sources[0]
  return (
    <div className="flex h-full flex-col items-center justify-center gap-4 overflow-y-auto p-6 text-center text-sm text-secondary">
      <div className="flex max-w-prose flex-col gap-1">
        <p className="font-medium text-main">{title}</p>
        <p>{body}</p>
      </div>
      {children}
      {running || source ? (
        <div className="flex flex-wrap justify-center gap-2">
          {running ? (
            <Button size="sm" variant="secondary" onClick={running.open}>
              {t("files.seeReplica", running.name)}
            </Button>
          ) : null}
          {source ? (
            <Button size="sm" variant="secondary" onClick={() => onEdit(source)}>
              {t("files.edit", source.name)}
            </Button>
          ) : null}
        </div>
      ) : null}
    </div>
  )
}

/** The image has no tar: its volumes can be read through a debug container that mounts them. */
export function DebugOffer({
  place,
  files,
  waiting,
  onWaiting,
}: {
  place: ContainerPlace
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
      <p className="max-w-prose">{t("files.addDebugBody")}</p>
      <Button variant="secondary" size="sm" onClick={start}>
        <CubeIcon aria-hidden="true" data-icon="inline-start" />
        {t("files.addDebug")}
      </Button>
      {dialog}
    </>
  )
}
