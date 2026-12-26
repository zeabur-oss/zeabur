// What the Logs tab chooses: whose log, of which run, and how it shows.
import { useState, type ReactNode } from "react"
import BroadcastIcon from "~icons/ph/broadcast"
import BroadcastFillIcon from "~icons/ph/broadcast-fill"
import CaretDownIcon from "~icons/ph/caret-down"
import CheckIcon from "~icons/ph/check"
import DotsThreeIcon from "~icons/ph/dots-three"
import DownloadSimpleIcon from "~icons/ph/download-simple"
import TerminalWindowIcon from "~icons/ph/terminal-window"

import type { Schemas } from "@/api/client"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import { podHealth, podReason, shortPodName, type Pod, type Service } from "@/model/service"
import { ranges } from "@/model/usage"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Menu,
  MenuContent,
  MenuItem,
  MenuSeparator,
  MenuTrigger,
} from "@zeabur-oss/design-system/components/menu"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@zeabur-oss/design-system/components/popover"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Toggle } from "@zeabur-oss/design-system/components/toggle"

/** Whose logs: a service's replicas, or a database's members. */
export interface LogSource {
  name: string
  pods: Pod[]
  /** The containers a pod runs, when the pod does not list them. */
  containers: string[]
  /** The workload whose earlier logs the log store keeps, when it does. */
  history?: Pick<Service, "kind" | "name">
  /** Opens a terminal in the pod, where one can be. */
  shell?: (pod: string, container?: string) => void
}

const podName = (source: LogSource, pod: Pod) =>
  source.history ? shortPodName(source.history, pod) : pod.name

/** The replica whose logs show, and the choice of another. */
export function PodPicker({
  source,
  pod,
  onPodChange,
}: {
  source: LogSource
  pod: Pod
  onPodChange: (pod: string) => void
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger
        render={<Button variant="outline" size="sm" className="max-w-full justify-start" />}
        aria-label={t("logs.podOf", pod.name)}
      >
        <StatusDot health={podHealth(pod)} />
        <span className="truncate" translate="no">
          {podName(source, pod)}
        </span>
        <CaretDownIcon aria-hidden="true" data-icon="inline-end" />
      </PopoverTrigger>
      <PopoverContent className="w-80">
        <ul className="flex flex-col">
          {source.pods.map((p) => (
            <li key={p.name}>
              <button
                type="button"
                onClick={() => {
                  onPodChange(p.name)
                  setOpen(false)
                }}
                className="flex h-9 w-full items-center gap-2 rounded-lg px-2 text-left text-xs hover:bg-muted"
              >
                <StatusDot health={podHealth(p)} />
                <span className="truncate font-mono">{p.name}</span>
                <span
                  className={cn(
                    "rounded px-1 type-nano font-medium",
                    p.ready ? "bg-ok/12 text-ok" : "bg-fail/10 text-fail",
                  )}
                >
                  {p.ready ? t("pod.ready") : (podReason(p) ?? t("pod.notReady"))}
                </span>
                <span className="ml-auto text-muted-foreground tabular-nums">
                  {t("pod.restarts", p.restarts)}
                </span>
                {p.name === pod.name ? <CheckIcon className="size-3.5" aria-hidden="true" /> : null}
              </button>
            </li>
          ))}
        </ul>
      </PopoverContent>
    </Popover>
  )
}

/** Which container's logs show, where there are several. */
export function ContainerPicker({
  names,
  chosen,
  onChange,
}: {
  names: string[]
  chosen?: string
  onChange: (name: string) => void
}) {
  const t = useT()
  if (names.length < 2 || !chosen) return null
  return (
    <Select
      size="sm"
      value={chosen}
      onValueChange={onChange}
      aria-label={t("logs.container")}
      translate="no"
      items={names.map((name) => ({ value: name, label: name }))}
    />
  )
}

export function FollowToggle({ on, onChange }: { on: boolean; onChange: (on: boolean) => void }) {
  const t = useT()
  return (
    <Toggle variant="outline" size="sm" pressed={on} onPressedChange={onChange}>
      {on ? <BroadcastFillIcon aria-hidden="true" /> : <BroadcastIcon aria-hidden="true" />}
      {t("logs.follow")}
    </Toggle>
  )
}

/** The run whose log shows: the one now, the one before the last restart, or with a range the log
 * store's lines of every replica. */
export type LiveRun = "current" | "previous"
export type Run = LiveRun | Schemas.PrometheusRange

/** Whether the run's log is the replica's own. */
export const isLive = (run: Run): run is LiveRun => run === "current" || run === "previous"

/** The runs to choose from; with `stored`, a log store can hold earlier logs. */
export function useRuns(stored: boolean): { value: Run; label: string }[] {
  const t = useT()
  return [
    { value: "current", label: t("logs.run.current") },
    { value: "previous", label: t("logs.run.previous") },
    ...(stored
      ? ranges.map((range) => ({
          value: range,
          label: t("logs.run.last", t(`usage.rangeLong.${range}`)),
        }))
      : []),
  ]
}

export function RunPicker({
  run,
  runs,
  onChange,
}: {
  run: Run
  runs: { value: Run; label: string }[]
  onChange: (run: Run) => void
}) {
  const t = useT()
  return (
    <Select
      size="sm"
      value={run}
      onValueChange={onChange}
      aria-label={t("logs.run")}
      items={runs}
    />
  )
}

export function LogOptionsMenu({
  timestamps,
  onTimestamps,
  wrap,
  onWrap,
  hasLines,
  onDownload,
  onShell,
}: {
  timestamps: boolean
  onTimestamps: (on: boolean) => void
  wrap: boolean
  onWrap: (on: boolean) => void
  /** Whether there is something to download, asked when the menu opens. */
  hasLines: () => boolean
  onDownload: () => void
  /** Opens a terminal in the replica, where one can be. */
  onShell?: () => void
}) {
  const t = useT()
  const [savable, setSavable] = useState(false)
  return (
    <Menu
      onOpenChange={(open) => {
        if (open) setSavable(hasLines())
      }}
    >
      <MenuTrigger
        render={<Button variant="outline" size="icon-sm" />}
        aria-label={t("logs.options")}
      >
        <DotsThreeIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent>
        <Check on={timestamps} onChange={onTimestamps}>
          {t("logs.timestamps")}
        </Check>
        <Check on={wrap} onChange={onWrap}>
          {t("logs.wrap")}
        </Check>
        <MenuSeparator />
        <MenuItem disabled={!savable} onClick={onDownload}>
          <DownloadSimpleIcon aria-hidden="true" />
          {t("logs.download")}
        </MenuItem>
        {onShell ? (
          <MenuItem onClick={onShell}>
            <TerminalWindowIcon aria-hidden="true" />
            {t("logs.openTerminal")}
          </MenuItem>
        ) : null}
      </MenuContent>
    </Menu>
  )
}

function Check({
  on,
  onChange,
  children,
}: {
  on: boolean
  onChange: (on: boolean) => void
  children: ReactNode
}) {
  return (
    <MenuItem role="menuitemcheckbox" aria-checked={on} onClick={() => onChange(!on)}>
      <CheckIcon aria-hidden="true" className={on ? undefined : "invisible"} />
      {children}
    </MenuItem>
  )
}
