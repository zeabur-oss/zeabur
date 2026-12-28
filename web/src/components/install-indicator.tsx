// The installs this tab runs while their dialog is closed. One install is one capsule; several are
// one summary capsule that opens a list. The state comes from the last plan.
import { useLayoutEffect, useRef, useState } from "react"
import CaretUpIcon from "~icons/ph/caret-up"

import { StatusDot } from "@/components/status"
import { useT, type Translate } from "@/i18n"
import { type Install, installs, isRunning } from "@/model/installs"
import { progressHealth, progressTitle } from "@/model/component-list"
import { cn } from "@/lib/utils"
import type { Health } from "@/model/service"

const healthOf = (install: Install): Health =>
  install.unread ? "warn" : install.plan ? progressHealth[install.plan.progress.verdict] : "idle"

function stateOf(t: Translate, install: Install, short = false) {
  const { plan, unread } = install
  if (!plan || unread) return t("components.word.unread")
  const { progress, steps } = plan
  const status = progressTitle(t, { ...progress, change: install.change }, install.name)
  if (short || steps.length < 2) return status
  const index = steps.findIndex((step) => step.id === progress.step)
  const current = index < 0 ? progress.completed?.length : index + 1
  return current
    ? [status, t("components.stepOf", current, steps.length)].join(t("common.sep"))
    : status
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
  className,
  children,
  ...props
}: React.ComponentProps<"button"> & { health: Health }) {
  return (
    <button
      type="button"
      className={cn(
        "pointer-events-auto relative flex max-w-screen min-h-9 items-center gap-2 overflow-hidden rounded-full border border-main bg-card px-3.5 py-1 text-sm text-pretty shadow-md hover:border-foreground/20 motion-safe:transition-all motion-safe:duration-fast motion-safe:ease-emphasized",
        className,
      )}
      {...props}
    >
      <StatusDot health={health} className="relative" />
      {children}
    </button>
  )
}

function One({ install, onOpen }: { install: Install; onOpen: () => void }) {
  const t = useT()
  return (
    <Capsule health={healthOf(install)} onClick={onOpen}>
      <span className="relative truncate font-medium" translate="no">
        {install.name}
      </span>
      <span className="relative text-muted-foreground" role="status">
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
  const running = shown.filter(isRunning)
  const stopped = shown.some((i) => !isRunning(i) && healthOf(i) !== "ok")
  const normal = running.length ? "progress" : "ok"
  const health: Health = shown.some((i) => healthOf(i) === "fail")
    ? "fail"
    : stopped
      ? "warn"
      : normal
  const installing = running.every((i) => i.action === "install" && !i.change)
  const summary =
    running.length === 0
      ? t(stopped ? "components.someStopped" : "components.allDone")
      : t(installing ? "components.installingCount" : "components.workingCount", running.length)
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
                <span className="ml-auto min-w-0 text-right text-muted-foreground tabular-nums">
                  {stateOf(t, install, true)}
                </span>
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
