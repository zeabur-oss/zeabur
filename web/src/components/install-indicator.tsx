// The component Jobs and the removals this tab runs while their dialog is closed. One is one
// capsule; several are one summary capsule that opens a list. A capsule fills as the work goes.
import { useQuery } from "@tanstack/react-query"
import { useLayoutEffect, useRef, useState } from "react"
import CaretUpIcon from "~icons/ph/caret-up"

import type { Schemas } from "@/api/client"
import { capabilitiesQuery } from "@/api/queries"
import { StatusDot } from "@/components/status"
import { useT, type Translate } from "@/i18n"
import { type Install, installs, progressOf } from "@/lib/installs"
import { cn } from "@/lib/utils"
import { jobShare, jobSteps } from "@/model/component-jobs"
import type { Health } from "@/model/service"

/** One capsule or row: a component Job, or a removal this tab applies step by step. */
interface Item {
  id: string
  name: string
  health: Health
  /** The part done, from 0 to 1. */
  share: number
  running: boolean
  install: boolean
  state: (t: Translate, short?: boolean) => string
}

const jobHealth = { running: "progress", succeeded: "ok", failed: "fail" } as const

function jobItem(job: Schemas.ComponentJob, name: string): Item {
  const { done, total } = jobSteps(job)
  return {
    id: job.component,
    name,
    health: jobHealth[job.state],
    share: job.state === "running" ? Math.max(jobShare(job), 0.05) : 1,
    running: job.state === "running",
    install: !job.removes,
    state: (t, short) => jobState(t, short, job, done, total),
  }
}

function jobState(
  t: Translate,
  short: boolean | undefined,
  job: Schemas.ComponentJob,
  done: number,
  total: number,
) {
  if (job.state === "succeeded")
    return t(job.removes ? "components.removed" : "components.installDone")
  if (job.state === "failed") return t(short ? "components.stopped" : "components.installStopped")
  if (total > 0) return t("components.progress", Math.min(done + 1, total), total)
  return t(job.removes ? "components.removing" : "components.installing")
}

function removalItem(install: Install): Item {
  const { done, total } = progressOf(install)
  return {
    id: install.id,
    name: install.name,
    health: install.running ? "progress" : install.plan?.done ? "ok" : "fail",
    share: !install.running ? 1 : total > 0 ? (done + 0.5) / total : 0.1,
    running: install.running,
    install: install.action === "install",
    state: (t, short) => {
      if (install.running)
        return total > 0
          ? t("components.progress", Math.min(done + 1, total), total)
          : t(install.action === "install" ? "components.installing" : "components.removing")
      if (install.plan?.done)
        return t(install.action === "install" ? "components.installDone" : "components.removed")
      return t(short ? "components.stopped" : "components.installStopped")
    },
  }
}

const fill: Record<Health, string> = {
  progress: "bg-progress/35",
  ok: "bg-ok/30",
  fail: "bg-fail/30",
  warn: "bg-warn/30",
  idle: "bg-idle/30",
}
const bar: Record<Health, string> = {
  progress: "bg-progress",
  ok: "bg-ok",
  fail: "bg-fail",
  warn: "bg-warn",
  idle: "bg-idle",
}

/** `opened`: the component whose dialog is open, which shows its install itself. */
export function InstallIndicator({
  jobs,
  opened,
  onOpen,
}: {
  jobs: Schemas.ComponentJob[]
  opened: string | undefined
  onOpen: (id: string) => void
}) {
  const capabilities = useQuery(capabilitiesQuery)
  const names = new Map(
    (capabilities.data?.items ?? []).flatMap((c) => c.components).map((c) => [c.id, c.displayName]),
  )
  const removals = installs.useValue().map(removalItem)
  const shown = [
    ...jobs.map((job) => jobItem(job, names.get(job.component) ?? job.component)),
    ...removals.filter((r) => !jobs.some((job) => job.component === r.id)),
  ].filter((item) => item.id !== opened)
  if (shown.length === 0) return null
  return (
    <div className="pointer-events-none fixed bottom-4 left-1/2 z-40 flex w-max -translate-x-1/2 flex-col items-center">
      {shown.length === 1 ? (
        <One install={shown[0]} onOpen={() => onOpen(shown[0].id)} />
      ) : (
        <Several shown={shown} onOpen={onOpen} />
      )}
    </div>
  )
}

function Capsule({
  health,
  share,
  className,
  children,
  ...props
}: React.ComponentProps<"button"> & { health: Health; share: number }) {
  return (
    <button
      type="button"
      className={cn(
        "pointer-events-auto relative flex h-9 items-center gap-2 overflow-hidden rounded-full border border-main bg-card px-3.5 text-sm whitespace-nowrap shadow-md hover:border-foreground/20 motion-safe:transition-all motion-safe:duration-fast motion-safe:ease-emphasized",
        className,
      )}
      {...props}
    >
      <span
        aria-hidden="true"
        className={cn(
          "absolute inset-y-0 left-0 w-(--share) motion-safe:transition-all motion-safe:duration-500",
          fill[health],
        )}
        style={{ "--share": `${share * 100}%` }}
      />
      <StatusDot health={health} className="relative" />
      {children}
    </button>
  )
}

function One({ install, onOpen }: { install: Item; onOpen: () => void }) {
  const t = useT()
  return (
    <Capsule health={install.health} share={install.share} onClick={onOpen}>
      <span className="relative font-medium" translate="no">
        {install.name}
      </span>
      <span className="relative text-muted-foreground tabular-nums" role="status">
        {install.state(t)}
      </span>
    </Capsule>
  )
}

/** The width of the capsule's face and the height of the list, kept current as either changes. */
function useSizes() {
  const face = useRef<HTMLSpanElement>(null)
  const list = useRef<HTMLUListElement>(null)
  const [sizes, setSizes] = useState({ face: 0, list: 0 })
  useLayoutEffect(() => {
    const measure = () =>
      setSizes({ face: face.current?.offsetWidth ?? 0, list: list.current?.offsetHeight ?? 0 })
    const observer = new ResizeObserver(measure)
    for (const element of [face.current, list.current]) if (element) observer.observe(element)
    return () => observer.disconnect()
  }, [])
  return { face, list, sizes }
}

function Several({ shown, onOpen }: { shown: Item[]; onOpen: (id: string) => void }) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const { face, list, sizes } = useSizes()
  const running = shown.filter((i) => i.running)
  const stopped = shown.some((i) => i.health === "fail")
  const health: Health = stopped ? "fail" : running.length ? "progress" : "ok"
  const summary =
    running.length === 0
      ? t(stopped ? "components.someStopped" : "components.allDone")
      : running.every((i) => i.install)
        ? t("components.installingCount", running.length)
        : t("components.workingCount", running.length)
  const share = shown.reduce((sum, i) => sum + i.share, 0) / shown.length
  return (
    // The capsule's face and the list sit inside one surface that grows and shrinks between them;
    // the 2px is the border.
    <div
      data-open={open ? "" : undefined}
      className="pointer-events-auto relative overflow-hidden border border-main bg-card shadow-md not-data-open:hover:border-foreground/20 data-open:shadow-lg morph-motion"
      style={{ "--closed-w": `${sizes.face + 2}px`, "--open-h": `${sizes.list + 36}px` }}
    >
      <ul
        ref={list}
        id="install-list"
        inert={!open}
        className="absolute bottom-8.5 left-1/2 flex w-80 -translate-x-1/2 flex-col gap-1 p-2 morph-content-motion"
      >
        {shown.map((install) => (
          <li key={install.id}>
            <button
              type="button"
              onClick={() => onOpen(install.id)}
              className="flex w-full flex-col gap-1.5 rounded-lg px-2.5 py-2 text-left text-sm hover:bg-muted"
            >
              <span className="flex w-full items-center gap-2">
                <StatusDot health={install.health} />
                <span className="truncate font-medium" translate="no">
                  {install.name}
                </span>
                <span className="ml-auto shrink-0 text-muted-foreground tabular-nums">
                  {install.state(t, true)}
                </span>
              </span>
              <span className="h-1 w-full overflow-hidden rounded-full bg-muted">
                <span
                  className={cn(
                    "block h-full rounded-full w-(--share) motion-safe:transition-all motion-safe:duration-500",
                    bar[install.health],
                  )}
                  style={{ "--share": `${install.share * 100}%` }}
                />
              </span>
            </button>
          </li>
        ))}
      </ul>
      <button
        type="button"
        aria-expanded={open}
        aria-controls="install-list"
        onClick={() => setOpen(!open)}
        className="group absolute inset-x-0 bottom-0 flex h-8.5 justify-center text-sm whitespace-nowrap"
        data-open={open ? "" : undefined}
      >
        <span
          aria-hidden="true"
          className={cn(
            "absolute inset-y-0 left-0 w-(--share) motion-safe:transition-all motion-safe:duration-500",
            fill[health],
          )}
          style={{ "--share": `${share * 100}%` }}
        />
        <span ref={face} className="relative flex w-max items-center gap-2 px-3.5">
          <StatusDot health={health} />
          <span className="font-medium" role="status">
            {summary}
          </span>
          <CaretUpIcon
            aria-hidden="true"
            className="size-3.5 text-muted-foreground group-data-open:rotate-180 motion-safe:transition-transform motion-safe:duration-fast motion-safe:ease-emphasized"
          />
        </span>
      </button>
    </div>
  )
}
