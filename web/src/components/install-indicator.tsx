// The installs this tab runs while their dialog is closed. One install is one capsule; several are
// one summary capsule that opens a list. A capsule fills as the install goes.
import { useLayoutEffect, useRef, useState } from "react"
import CaretUpIcon from "~icons/ph/caret-up"

import { StatusDot } from "@/components/status"
import { useT, type Translate } from "@/i18n"
import { type Install, installs, progressOf } from "@/lib/installs"
import { cn } from "@/lib/utils"
import type { Health } from "@/model/service"

const healthOf = (install: Install): Health =>
  install.running ? "progress" : install.plan?.done ? "ok" : "fail"

/** The part done, from 0 to 1: a step in progress counts as half. */
function doneShare(install: Install) {
  if (!install.running) return 1
  const { done, total } = progressOf(install)
  return total > 0 ? (done + 0.5) / total : 0.1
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

function stateOf(t: Translate, install: Install, short = false) {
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

function Several({ shown, onOpen }: { shown: Install[]; onOpen: (id: string) => void }) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const { face, list, sizes } = useSizes()
  const running = shown.filter((i) => i.running)
  const stopped = shown.some((i) => healthOf(i) === "fail")
  const health: Health = stopped ? "fail" : running.length ? "progress" : "ok"
  const summary =
    running.length === 0
      ? t(stopped ? "components.someStopped" : "components.allDone")
      : running.every((i) => i.action === "install")
        ? t("components.installingCount", running.length)
        : t("components.workingCount", running.length)
  const share = shown.reduce((sum, i) => sum + doneShare(i), 0) / shown.length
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
