import { Link } from "@tanstack/react-router"
import { useQuery } from "@tanstack/react-query"
import { lazy, Suspense, useState } from "react"
import { toast } from "sonner"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"
import BracketsCurlyIcon from "~icons/ph/brackets-curly"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretRightIcon from "~icons/ph/caret-right"
import CopyIcon from "~icons/ph/copy"
import DotsThreeIcon from "~icons/ph/dots-three"

import { useLogsReadable } from "@/api/logs-access"
import { usageQuery } from "@/api/queries"
import { More } from "@/components/bits"
import { GatedMenuItem, GateTip, useGate } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { usePlanner } from "@/components/plan/planner"
import { plainReason, StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { openShell } from "@/lib/dock"
import { formatAgo } from "@/lib/format"
import { podLogsLink, podObjectLink } from "@/lib/place"
import { useQuantityFormat } from "@/lib/quantity"
import {
  healthRank,
  isTask,
  lastStop,
  podRuns,
  replicaCounts,
  serviceOfPod,
  shortPodName,
  statusOf,
  type Pod,
  type Service,
} from "@/model/service"
import { measured, nearLimit, templateAmounts, type Measured } from "@/model/usage"
import type { ServicePlace } from "@/routes/search"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@zeabur-oss/design-system/components/popover"
import { SwapText } from "@zeabur-oss/design-system/components/swap-text"

const ReplicaFiles = lazy(() =>
  import("@/routes/service/files").then((m) => ({ default: m.ReplicaFiles })),
)

const DOTS = 5

/** The service's replica count, which opens the replicas, the ones in trouble first. */
export function ReplicasMenu({
  project,
  service,
  onTab,
}: {
  project: string
  service: Service
  onTab: (place: ServicePlace) => void
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const [files, setFiles] = useState<string>()
  const planner = usePlanner(project)
  const { ready, desired } = replicaCounts(service)
  const pods = service.pods.toSorted((a, b) => healthRank[a.health] - healthRank[b.health])
  if (!service.replicas && pods.length === 0) return null
  const counted = isTask(service.kind)
    ? t("replicas.count", pods.length)
    : t("replicas.ready", ready, desired)
  const leave = (then?: () => void) => () => {
    setOpen(false)
    then?.()
  }
  const restart = (pod: Pod) =>
    planner.plan({
      title: t("title.restartReplica", shortPodName(service, pod)),
      changes: [
        { op: "delete", resource: { group: "", version: "v1", resource: "pods" }, name: pod.name },
      ],
      service: { kind: service.kind, name: service.name },
    })
  return (
    <>
      <Popover open={open} onOpenChange={setOpen}>
        <PopoverTrigger
          render={<Button variant="outline" size="sm" />}
          aria-label={counted}
          title={counted}
        >
          <span aria-hidden="true" className="flex gap-1 empty:hidden">
            {pods.slice(0, DOTS).map((pod) => (
              <StatusDot key={pod.name} health={pod.health} />
            ))}
          </span>
          <span className="tabular-nums sm:hidden">{desired}</span>
          <span className="max-sm:hidden">
            <SwapText variant="number">{t("replicas.count", desired)}</SwapText>
          </span>
          <CaretDownIcon aria-hidden="true" data-icon="inline-end" />
        </PopoverTrigger>
        <PopoverContent
          align="end"
          aria-label={t("pod.pods")}
          className="w-108 max-w-(--available-width)"
        >
          <div className="-m-1">
            <div className="flex items-start justify-between gap-3 px-4 py-3">
              <div className="flex min-w-0 flex-col gap-0.5">
                <h2 className="type-body font-medium text-main">{counted}</h2>
                <Servers pods={pods} />
              </div>
              {service.kind === "Deployment" || service.kind === "StatefulSet" ? (
                <More onClick={leave(() => onTab("compute"))}>{t("overview.replicaSettings")}</More>
              ) : null}
            </div>
            <ReplicaList
              project={project}
              service={service}
              pods={pods}
              onLeave={leave()}
              onFiles={(pod) => leave(() => setFiles(pod))()}
              onRestart={(pod) => leave(() => restart(pod))()}
            />
            {statusOf(service).unchecked ? (
              <div className="flex flex-col items-start gap-1 border-t border-v2-border px-4 py-3 type-meta text-secondary">
                <p>{t("status.uncheckedWhy")}</p>
                <More onClick={leave(() => onTab("health-checks"))}>
                  {t("status.addTrafficCheck")}
                </More>
              </div>
            ) : null}
          </div>
        </PopoverContent>
      </Popover>
      {planner.dialog}
      <Drawer
        open={files !== undefined}
        onOpenChange={(next) => {
          if (!next) setFiles(undefined)
        }}
        title={t("tab.files")}
        closeLabel={t("common.close")}
        size="xl"
      >
        {files ? (
          <Suspense fallback={<LoadingRows label={t("files.loading")} />}>
            <ReplicaFiles project={project} service={service} first={files} />
          </Suspense>
        ) : null}
      </Drawer>
    </>
  )
}

/** On how many servers several replicas run. */
function Servers({ pods }: { pods: Pod[] }) {
  const t = useT()
  const nodes = new Set(pods.map((pod) => pod.node).filter((node) => !!node))
  const [only] = nodes
  if (pods.length < 2 || !only) return null
  return (
    <p className="type-meta text-secondary">
      {nodes.size === 1 ? t("replicas.oneServer", only) : t("replicas.servers", nodes.size)}
    </p>
  )
}

function ReplicaList({
  project,
  service,
  pods,
  onLeave,
  onFiles,
  onRestart,
}: {
  project: string
  service: Service
  pods: Pod[]
  onLeave: () => void
  onFiles: (pod: string) => void
  onRestart: (pod: Pod) => void
}) {
  const t = useT()
  const usage = useQuery(usageQuery(project)).data
  const samples = new Map(measured(service, usage).map((sample) => [sample.pod.name, sample]))
  const { limits } = templateAmounts(service)
  if (pods.length === 0)
    return (
      <p className="border-t border-v2-border px-4 py-3 type-body text-secondary">
        {t("pod.none")}
      </p>
    )
  return (
    <ul className="max-h-96 divide-y divide-v2-border overflow-y-auto border-t border-v2-border">
      {pods.map((pod) => {
        const name = shortPodName(service, pod)
        return (
          <li key={pod.name} className="flex flex-col gap-1 px-4 py-2.5">
            <div className="flex min-h-7 min-w-0 items-center gap-2">
              <StatusDot health={pod.health} />
              <span
                className="min-w-0 truncate font-mono text-sm font-medium text-main"
                translate="no"
                title={pod.name}
              >
                {name}
              </span>
              <ReplicaActions
                project={project}
                service={service}
                pod={pod}
                onLeave={onLeave}
                onFiles={() => onFiles(pod.name)}
                onRestart={() => onRestart(pod)}
              />
            </div>
            <ReplicaFacts pod={pod} sample={samples.get(pod.name)} memoryLimit={limits.memory} />
            <LastRestart project={project} service={service} pod={pod} onLeave={onLeave} />
          </li>
        )
      })}
    </ul>
  )
}

function ReplicaFacts({
  pod,
  sample,
  memoryLimit,
}: {
  pod: Pod
  sample?: Measured
  memoryLimit?: number
}) {
  const t = useT()
  const { locale } = useI18n()
  const word = plainReason(t, pod.cause) ?? t(pod.ready ? "pod.ready" : "pod.notReady")
  return (
    <p className="flex flex-wrap gap-x-3 pl-4 type-meta text-secondary tabular-nums">
      <span className={pod.health === "ok" ? "sr-only" : "text-main"}>{word}</span>
      {pod.node ? <span translate="no">{pod.node}</span> : null}
      {pod.createdAt ? (
        <span>{t("overview.started", formatAgo(pod.createdAt, locale))}</span>
      ) : null}
      <ReplicaUsage cpu={sample?.cpu} memory={sample?.memory} memoryLimit={memoryLimit} />
    </p>
  )
}

/** CPU in millicores and memory in bytes; nothing for what was not measured. */
function ReplicaUsage({
  cpu,
  memory,
  memoryLimit,
}: {
  cpu?: number
  memory?: number
  memoryLimit?: number
}) {
  const t = useT()
  const format = useQuantityFormat()
  const near = nearLimit(memory, memoryLimit)
  return (
    <>
      {cpu === undefined ? null : <span>{format.cpu(cpu)}</span>}
      {memory === undefined ? null : (
        <span className={near ? "text-warn-strong" : undefined}>
          {near ? t("replicas.nearLimit", format.memory(memory)) : format.memory(memory)}
        </span>
      )}
    </>
  )
}

/** How often the replica restarted, why the last time, and the logs from before it. */
function LastRestart({
  project,
  service,
  pod,
  onLeave,
}: {
  project: string
  service: Service
  pod: Pod
  onLeave: () => void
}) {
  const t = useT()
  const { locale } = useI18n()
  const logs = useLogsReadable(project)
  if (pod.restarts === 0) return null
  const stop = lastStop(pod)
  const ago = stop?.finished ? formatAgo(stop.finished, locale) : undefined
  return (
    <div className="flex flex-col items-start gap-1 pl-4 type-meta text-secondary">
      <p>
        {stop
          ? t(
              stop.reason === "OOMKilled" ? "replicas.lastOutOfMemory" : "replicas.lastExit",
              pod.restarts,
              stop.code,
              ago,
            )
          : t("pod.restarts", pod.restarts)}
      </p>
      {logs ? (
        <Link
          {...podLogsLink(project, service, pod.name, {
            previous: true,
            container: stop?.container,
          })}
          onClick={onLeave}
          className="flex items-center gap-0.5 rounded text-xs font-medium text-secondary hover:text-main"
        >
          {t("replicas.previousLogs")}
          <CaretRightIcon className="size-3.5" aria-hidden="true" />
        </Link>
      ) : null}
    </div>
  )
}

function ReplicaActions({
  project,
  service,
  pod,
  onLeave,
  onFiles,
  onRestart,
}: {
  project: string
  service: Service
  pod: Pod
  onLeave: () => void
  onFiles: () => void
  onRestart: () => void
}) {
  const t = useT()
  const logs = useLogsReadable(project)
  const terminal = useGate(project, "openTerminal")
  const change = useGate(project, "changeServices")
  const copyName = () =>
    navigator.clipboard.writeText(pod.name).then(
      () => toast.success(t("common.copied")),
      () => undefined,
    )
  return (
    <span className="-mr-2 ml-auto flex shrink-0 items-center">
      {logs ? (
        <Link
          {...podLogsLink(project, service, pod.name)}
          onClick={onLeave}
          className={buttonVariants({ variant: "ghost", size: "xs" })}
          aria-label={t("pod.logsOf", pod.name)}
        >
          {t("tab.logs")}
        </Link>
      ) : null}
      {!isTask(service.kind) && podRuns(pod) ? (
        <GateTip gate={terminal}>
          <Button
            variant="ghost"
            size="xs"
            aria-label={t("pod.terminalOf", pod.name)}
            onClick={() => {
              onLeave()
              openShell(project, service, pod.name)
            }}
          >
            {t("tab.terminal")}
          </Button>
        </GateTip>
      ) : null}
      <Button variant="ghost" size="xs" aria-label={t("pod.filesOf", pod.name)} onClick={onFiles}>
        {t("tab.files")}
      </Button>
      <Menu>
        <MenuTrigger
          render={
            <Button variant="muted" size="icon-xs" aria-label={t("replicas.more", pod.name)} />
          }
        >
          <DotsThreeIcon aria-hidden="true" />
        </MenuTrigger>
        <MenuContent align="end">
          {serviceOfPod([service], pod.name) ? (
            <GatedMenuItem gate={change} onClick={onRestart}>
              <ArrowClockwiseIcon aria-hidden="true" />
              {t("replicas.restart")}
            </GatedMenuItem>
          ) : null}
          <MenuItem onClick={() => void copyName()}>
            <CopyIcon aria-hidden="true" />
            {t("replicas.copyName")}
          </MenuItem>
          <MenuItem render={<Link {...podObjectLink(project, pod.name)} />}>
            <BracketsCurlyIcon aria-hidden="true" />
            {t("replicas.yaml")}
          </MenuItem>
        </MenuContent>
      </Menu>
    </span>
  )
}
