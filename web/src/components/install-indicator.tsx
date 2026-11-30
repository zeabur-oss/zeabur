// The installs this tab runs while their dialog is closed. One install is one capsule; several are
// one summary capsule that opens a list. A capsule fills as the install goes.
import { useState } from "react"
import CaretUpIcon from "~icons/ph/caret-up"

import { usePresence } from "@zeabur-oss/design-system/components/presence"
import { InstallIndicatorPrototype, prototypeVariant } from "@/components/install-indicator.prototype"
import { StatusDot } from "@/components/status"
import { useT, type Translate } from "@/i18n"
import { type Install, installs, progressOf } from "@/lib/installs"
import { cn } from "@/lib/utils"
import type { Health } from "@/model/service"

export const healthOf = (install: Install): Health =>
  install.running ? "progress" : install.plan?.done ? "ok" : "fail"

/** The part done, from 0 to 1: a step in progress counts as half. */
export function doneShare(install: Install) {
  if (!install.running) return 1
  const { done, total } = progressOf(install)
  return total > 0 ? (done + 0.5) / total : 0.1
}

export const fill: Record<Health, string> = {
  progress: "bg-progress/35",
  ok: "bg-ok/30",
  fail: "bg-fail/30",
  warn: "bg-warn/30",
  idle: "bg-idle/30",
}
export const bar: Record<Health, string> = {
  progress: "bg-progress",
  ok: "bg-ok",
  fail: "bg-fail",
  warn: "bg-warn",
  idle: "bg-idle",
}

export function stateOf(t: Translate, install: Install, short = false) {
  const { done, total } = progressOf(install)
  if (install.running)
    return total > 0
      ? t("components.progress", Math.min(done + 1, total), total)
      : t(install.action === "install" ? "components.installing" : "components.removing")
  if (install.plan?.done)
    return t(install.action === "install" ? "components.installDone" : "components.removed")
  return t(short ? "components.stopped" : "components.installStopped")
}

/** `opened`: the component whose dialog is open, which shows its install itself. */
export function InstallIndicator({
  opened,
  onOpen,
}: {
  opened: string | undefined
  onOpen: (id: string) => void
}) {
  const shown = installs.useValue().filter((i) => i.id !== opened)
  if (prototypeVariant()) return <InstallIndicatorPrototype onOpen={onOpen} />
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

function One({ install, onOpen }: { install: Install; onOpen: () => void }) {
  const t = useT()
  return (
    <Capsule health={healthOf(install)} share={doneShare(install)} onClick={onOpen}>
      <span className="relative font-medium" translate="no">
        {install.name}
      </span>
      <span className="relative text-muted-foreground tabular-nums" role="status">
        {stateOf(t, install)}
      </span>
    </Capsule>
  )
}

function Several({ shown, onOpen }: { shown: Install[]; onOpen: (id: string) => void }) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const list = usePresence<HTMLUListElement>(open)
  const running = shown.filter((i) => i.running)
  const stopped = shown.some((i) => healthOf(i) === "fail")
  const health: Health = stopped ? "fail" : running.length ? "progress" : "ok"
  const summary =
    running.length === 0
      ? t(stopped ? "components.someStopped" : "components.allDone")
      : running.every((i) => i.action === "install")
        ? t("components.installingCount", running.length)
        : t("components.workingCount", running.length)
  return (
    <div className="relative">
      {list.mounted ? (
        <ul
          {...list.props}
          id="install-list"
          className="pointer-events-auto absolute bottom-full left-1/2 -ml-40 mb-2 flex w-80 flex-col gap-1 rounded-2xl border border-main bg-card p-2 shadow-lg funnel-motion"
        >
          {shown.map((install) => (
            <li key={install.id}>
              <button
                type="button"
                onClick={() => onOpen(install.id)}
                className="flex w-full flex-col gap-1.5 rounded-lg px-2.5 py-2 text-left text-sm hover:bg-muted"
              >
                <span className="flex w-full items-center gap-2">
                  <StatusDot health={healthOf(install)} />
                  <span className="truncate font-medium" translate="no">
                    {install.name}
                  </span>
                  <span className="ml-auto shrink-0 text-muted-foreground tabular-nums">
                    {stateOf(t, install, true)}
                  </span>
                </span>
                <span className="h-1 w-full overflow-hidden rounded-full bg-muted">
                  <span
                    className={cn(
                      "block h-full rounded-full w-(--share) motion-safe:transition-all motion-safe:duration-500",
                      bar[healthOf(install)],
                    )}
                    style={{ "--share": `${doneShare(install) * 100}%` }}
                  />
                </span>
              </button>
            </li>
          ))}
        </ul>
      ) : null}
      <Capsule
        health={health}
        share={shown.reduce((sum, i) => sum + doneShare(i), 0) / shown.length}
        aria-expanded={open}
        aria-controls="install-list"
        onClick={() => setOpen(!open)}
        className="group"
        data-open={open ? "" : undefined}
      >
        <span className="relative font-medium" role="status">
          {summary}
        </span>
        <CaretUpIcon
          aria-hidden="true"
          className="relative ml-auto size-3.5 text-muted-foreground group-data-open:rotate-180 motion-safe:transition-transform motion-safe:duration-fast motion-safe:ease-emphasized"
        />
      </Capsule>
    </div>
  )
}
