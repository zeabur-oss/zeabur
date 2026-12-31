import { copyText } from "@/lib/copy"
import { Link } from "@tanstack/react-router"
import { useQuery } from "@tanstack/react-query"
import { useRef, useState, type RefObject } from "react"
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
import { type Gate, GatedMenuItem, GateTip, useGate } from "@/components/gate"
import { useOpening, useOpenTerminal, useOwnTerminal } from "@/components/open-terminal"
import { usePlanner } from "@/components/plan/planner"
import { plainReason, StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { podLogsLink, podObjectLink, serviceLink } from "@/lib/place"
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
import type { ServicePlace } from "@/lib/page-places"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@zeabur-oss/design-system/components/popover"
import { SwapText } from "@zeabur-oss/design-system/components/swap-text"

/** Whether a service has a count of replicas to show. A schedule has runs instead. */
const hasReplicas = ({ schedule, replicas, pods }: Service) =>
  !schedule && (replicas != null || pods.length > 0)

/** The list of replicas, which the count opens, and on a phone the menu while it has the count. */
export function useReplicasList(service: Service, menu: RefObject<HTMLElement | null>) {
  const [open, setOpen] = useState(false)
  const fromMenu = useRef(false)
  const popup = useRef<HTMLDivElement>(null)
  return {
    shown: hasReplicas(service),
    open,
    popup,
    toggle: (next: boolean) => {
      if (next) fromMenu.current = false
      setOpen(next)
    },
    openFromMenu: () => {
      fromMenu.current = true
      setOpen(true)
    },
    /**
     * Where the keyboard goes once the list is gone: to what opened it, but not when the person is
     * already somewhere else, such as in a menu that would close.
     */
    finalFocus: () => {
      const now = document.activeElement
      if (now !== document.body && !popup.current?.contains(now)) return false
      return fromMenu.current ? menu.current : true
    },
  }
}

/** The service's replica count, which opens the replicas, the ones in trouble first. */
export function ReplicasMenu({
  project,
  service,
  list: { shown, open, popup, toggle: setOpen, finalFocus },
  onTab,
}: {
  project: string
  service: Service
  list: ReturnType<typeof useReplicasList>
  onTab: (place: ServicePlace) => void
}) {
  const t = useT()
  const planner = usePlanner(project)
  const { ready, desired } = replicaCounts(service)
  const pods = service.pods.toSorted((a, b) => healthRank[a.health] - healthRank[b.health])
  if (!shown) return null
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
          render={<Button variant="secondary" />}
          aria-label={counted}
          title={counted}
        >
          <span className="tabular-nums @3xl/bar:hidden">{desired}</span>
          <span className="hidden @3xl/bar:inline">
            <SwapText variant="number">{t("replicas.count", desired)}</SwapText>
          </span>
          <CaretDownIcon aria-hidden="true" data-icon="inline-end" />
        </PopoverTrigger>
        <PopoverContent
          ref={popup}
          align="end"
          aria-label={t("pod.pods")}
          finalFocus={finalFocus}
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
  onRestart,
}: {
  project: string
  service: Service
  pods: Pod[]
  onLeave: () => void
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
  onRestart,
}: {
  project: string
  service: Service
  pod: Pod
  onLeave: () => void
  onRestart: () => void
}) {
  const t = useT()
  const open = useOpenTerminal()
  const own = useOwnTerminal()
  const logs = useLogsReadable(project)
  const terminal = useGate(project, "openTerminal")
  const change = useGate(project, "changeServices")
  const copyName = () => copyText(pod.name, () => toast.success(t("common.copied")))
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
        <TerminalButton
          pod={pod}
          gate={terminal}
          onOpen={(container) => {
            if (own !== "app") onLeave()
            open.service(project, service, pod.name, container)
          }}
        />
      ) : null}
      <Link
        {...serviceLink(project, service, { tab: "files", pod: pod.name })}
        onClick={onLeave}
        className={buttonVariants({ variant: "ghost", size: "xs" })}
        aria-label={t("pod.filesOf", pod.name)}
      >
        {t("tab.files")}
      </Link>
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

/** Outside the dock, which has a choice of its own, a replica with several containers asks which. */
function TerminalButton({
  pod,
  gate,
  onOpen,
}: {
  pod: Pod
  gate: Gate
  onOpen: (container?: string) => void
}) {
  const t = useT()
  const asks = useOwnTerminal() === "app" && pod.containers.length > 1
  const look = {
    variant: "ghost",
    size: "xs",
    "aria-label": t("pod.terminalOf", pod.name),
    loading: useOpening("container", pod.name),
  } as const
  if (!asks)
    return (
      <GateTip gate={gate}>
        <Button {...look} onClick={() => onOpen()}>
          {t("tab.terminal")}
        </Button>
      </GateTip>
    )
  return (
    <Menu>
      <GateTip gate={gate}>
        <MenuTrigger render={<Button {...look} />}>{t("tab.terminal")}</MenuTrigger>
      </GateTip>
      <MenuContent align="end">
        {pod.containers.map((name) => (
          <MenuItem key={name} onClick={() => onOpen(name)}>
            <span translate="no">{name}</span>
          </MenuItem>
        ))}
      </MenuContent>
    </Menu>
  )
}
