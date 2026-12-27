// How a service stands in words, and the actions on its version: a new one, or going back.
import HammerIcon from "~icons/ph/hammer"
import PackageIcon from "~icons/ph/package"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { ActButton, type Act } from "@/components/act"
import { More } from "@/components/bits"
import { useGate, useHereGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { UploadProgress } from "@/components/upload-folder"
import { quiet, type ButtonLook } from "@/components/wrong-port"
import { useI18n, useSentence, useT } from "@/i18n"
import { formatAgo, formatDuration, formatTime } from "@/lib/format"
import { buildChoices } from "@/model/builds"
import type { Overview } from "@/model/overview"
import { sinceOf } from "@/model/recent"
import { replicaCounts, statusOf, type Service } from "@/model/service"
import type { ServicePlace } from "@/routes/search"
import { SourceDialog } from "@/routes/service/choose-source"
import { UploadAction, useServiceBuilds } from "@/routes/service/builds"
import { Button } from "@zeabur-oss/design-system/components/button"
import { SwapText } from "@zeabur-oss/design-system/components/swap-text"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

type OnTab = (place: ServicePlace, pod?: string) => void
type RolloutProgress = Schemas.RolloutProgress

interface Standing {
  project: string
  service: Service
  onTab: OnTab
}

export function Since({ of }: { of: Parameters<typeof sinceOf>[0] }) {
  const t = useT()
  const { locale } = useI18n()
  const since = sinceOf(of)
  if (!since) return null
  const { as, at } = since
  const ago = formatAgo(at, locale)
  const words = {
    stopped: () => t("overview.lastStopped", ago),
    waiting: () => t("overview.waitingFor", formatDuration(Date.now() - Date.parse(at), locale, 1)),
    started: () => t("overview.started", ago),
  }
  return (
    <Tooltip content={formatTime(at, locale)}>
      <time dateTime={at}>{words[as]()}</time>
    </Tooltip>
  )
}

export function LogsButton({ project, onTab }: { project: string; onTab: OnTab }) {
  const t = useT()
  if (!useLogsReadable(project)) return null
  return (
    <Button variant="secondary" onClick={() => onTab("logs")}>
      {t("deployments.seeLogs")}
    </Button>
  )
}

/** Building a service again from its source, or opening its image where none is built. */
export function useNewVersion({ project, service, onTab }: Standing) {
  const t = useT()
  const build = useHereGate("build")
  const change = useHereGate("changeServices")
  const { plan, dialog } = usePlanner(project, undefined, true)
  const [choosing, setChoosing] = useState(false)
  const first = service.containers.find((c) => service.buildSources?.[c.name])?.name
  const made = first && service.buildSources?.[first]?.build
  const choice = buildChoices(service).find((c) => c.container === first && !c.build)
  if (service.kind === "Job" || (service.provenance.tool && !made))
    return { act: undefined, dialog: null }
  if (choice)
    return {
      act: {
        label: t("builds.rebuild"),
        icon: HammerIcon,
        // The choice is written to the service.
        gate: change.open ? build : change,
        run: () => setChoosing(true),
      },
      dialog: choosing ? (
        <SourceDialog
          project={project}
          service={service}
          choice={choice}
          rebuild
          close={() => setChoosing(false)}
        />
      ) : null,
    }
  const act: Act = made
    ? {
        label: t("builds.rebuild"),
        icon: HammerIcon,
        gate: build,
        run: () =>
          void plan({
            title: t("title.rebuild", made),
            changes: [{ op: "rebuild", build: made }],
          }),
      }
    : {
        label: t("overview.updateImage"),
        icon: PackageIcon,
        gate: change,
        run: () => onTab("images"),
      }
  return { act, dialog }
}

export function NewVersion(props: Standing) {
  const { act, dialog } = useNewVersion(props)
  if (!act) return null
  return (
    <>
      <ActButton act={{ ...act, icon: undefined }} variant="secondary" />
      {dialog}
    </>
  )
}

export const isBuilding = (service: Service) =>
  ["building", "waitingUpload"].includes(statusOf(service).word)

/** The build a service waits for before its first image. */
export function BuildActions({ project, service, onTab }: Standing) {
  const t = useT()
  const build = useServiceBuilds(project, service).built[0]?.build
  const waits = statusOf(service).word === "waitingUpload" && build?.archive
  return (
    <>
      <More onClick={() => onTab("deployments")}>{t("overview.seeBuild")}</More>
      {waits ? <UploadAction project={project} build={build.name} primary /> : null}
    </>
  )
}

/** How far a build's upload has come. */
export function Uploading({ project, service }: Omit<Standing, "onTab">) {
  const upload = useServiceBuilds(project, service).built.find(({ build }) => build.archive)
  if (!isBuilding(service) || !upload) return null
  return <UploadProgress project={project} build={upload.build.name} />
}

/**
 * How far the newest release has come, from its own replicas. Without the releases (ReplicaSets
 * the person may not read) its replicas can't be told from older ones, so the service's are said.
 */
function useProgressWords() {
  const t = useT()
  return (service: Service, { revision, updatedReady, desired }: RolloutProgress) => {
    const counts = replicaCounts(service)
    return revision != null
      ? t("rollout.ready", updatedReady, desired)
      : t("overview.someReady", counts.ready, desired)
  }
}

export function Progress({ service, rollout }: { service: Service; rollout: RolloutProgress }) {
  const t = useT()
  const write = useSentence()
  const text = useProgressWords()(service, rollout)
  return (
    <span className="flex flex-wrap items-center gap-x-3">
      {rollout.status === "progressing" ? null : <span>{write(rollout.message)}</span>}
      <span className="tabular-nums">
        <SwapText variant="number">{text}</SwapText>
      </span>
      {rollout.old > 0 ? <span>{t("rollout.older", rollout.old)}</span> : null}
    </span>
  )
}

const heldLabels = {
  waits: "rollout.waitsLine",
  stuck: "rollout.stuckLine",
  notReady: "status.notReady",
} as const

/** The release that the first problem holds back. */
export function HeldRelease({
  project,
  service,
  said,
  rollout,
}: {
  project: string
  service: Service
  said: Overview
  rollout?: RolloutProgress
}) {
  const t = useT()
  if (said.rollout.as !== "line" || !rollout) return null
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
      <p className="min-w-0 flex-1 basis-60">
        <span className="font-medium">
          {t(heldLabels[said.rollout.label])}
          {t("common.colon")}
        </span>
        <span className="tabular-nums">
          {t("rollout.ready", rollout.updatedReady, rollout.desired)}
        </span>
      </p>
      <RollBack project={project} service={service} plan={rollout.rollback} />
    </div>
  )
}

/** Going back with `plan`; nothing without one. */
export function useRollBack(project: string, service: Service, plan?: Schemas.PlanRequest | null) {
  const t = useT()
  const planner = usePlanner(project)
  const gate = useGate(project, "changeServices")
  const act: Act | undefined = plan
    ? {
        label: t("rollout.rollBackButton"),
        gate,
        run: () =>
          void planner.plan({
            title: t("rollout.rollBack", service.name),
            changes: plan.changes,
            service: { kind: service.kind, name: service.name },
          }),
      }
    : undefined
  return { act, dialog: planner.dialog }
}

export function RollBack({
  project,
  service,
  plan,
  look = quiet,
}: {
  project: string
  service: Service
  plan?: Schemas.PlanRequest | null
  look?: ButtonLook
}) {
  const { act, dialog } = useRollBack(project, service, plan)
  if (!act) return null
  return (
    <>
      <ActButton act={act} {...look} />
      {dialog}
    </>
  )
}
