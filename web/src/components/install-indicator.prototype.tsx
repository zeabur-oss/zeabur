// PROTOTYPE, throw away. Three designs for several installs at once, switched with ?variant=A|B|C.
// ?mock adds fake installs when none run.
import { useEffect, useState } from "react"

import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { type Install, installs, progressOf } from "@/lib/installs"
import { cn } from "@/lib/utils"
import type { Health } from "@/model/service"

type Props = { opened: string | undefined; onOpen: (id: string) => void }

const step = (state: string) => ({ state }) as never
const mock = (id: string, name: string, done: number, total: number, extra: Partial<Install> = {}) =>
  ({
    id,
    name,
    action: "install",
    values: {},
    running: true,
    plan: { steps: Array.from({ length: total }, (_, i) => step(i < done ? "ready" : "pending")), checks: [], done: false },
    ...extra,
  }) as unknown as Install

const MOCKS = [
  mock("victoria-logs", "VictoriaLogs", 1, 3),
  mock("keda-http", "KEDA HTTP Add-on", 0, 2),
  mock("cert-manager", "cert-manager", 2, 2, { running: false, plan: { steps: [step("ready"), step("ready")], checks: [], done: true } as never }),
]

export const prototypeVariant = () => new URLSearchParams(window.location.search).get("variant")

const healthOf = (i: Install): Health => (i.running ? "progress" : i.plan?.done ? "ok" : "fail")
const ratio = (i: Install) => {
  const { done, total } = progressOf(i)
  return i.running ? (total ? (done + 0.5) / total : 0.15) : 1
}
const fill = (i: Install) =>
  i.running ? "bg-progress/35" : i.plan?.done ? "bg-ok/30" : "bg-fail/30"

function useState_(i: Install) {
  const t = useT()
  const { done, total } = progressOf(i)
  if (i.running) return total > 0 ? `${Math.min(done + 1, total)}/${total}` : t("components.installing")
  return i.plan?.done ? t("components.installDone") : t("components.installStopped")
}

/** A capsule whose background fills with the install's progress. */
function Capsule({ install, onOpen, className }: { install: Install; onOpen: () => void; className?: string }) {
  const state = useState_(install)
  return (
    <button
      type="button"
      onClick={onOpen}
      className={cn(
        "relative flex h-9 items-center gap-2 overflow-hidden whitespace-nowrap rounded-full border border-main bg-card px-3.5 text-sm shadow-md hover:border-foreground/20",
        className,
      )}
    >
      <span
        aria-hidden="true"
        className={cn("absolute inset-y-0 left-0 transition-[width] duration-500", fill(install))}
        style={{ width: `${ratio(install) * 100}%` }}
      />
      <StatusDot health={healthOf(install)} className="relative" />
      <span className="relative font-medium" translate="no">
        {install.name}
      </span>
      <span className="relative ml-auto pl-2 text-muted-foreground tabular-nums" role="status">
        {state}
      </span>
    </button>
  )
}

/** A: one filled capsule plus a "+N" chip; the chip opens the others above it. */
function VariantA({ shown, onOpen }: { shown: Install[]; onOpen: (id: string) => void }) {
  const [open, setOpen] = useState(false)
  const [first, ...rest] = shown
  return (
    <div className="fixed bottom-4 left-1/2 z-40 flex w-max -translate-x-1/2 flex-col items-stretch gap-2">
      {open ? (
        <ul className="flex flex-col gap-2">
          {rest.map((i) => (
            <li key={i.id}>
              <Capsule install={i} onOpen={() => onOpen(i.id)} className="w-full" />
            </li>
          ))}
        </ul>
      ) : null}
      <div className="flex items-center gap-1.5">
        <Capsule install={first} onOpen={() => onOpen(first.id)} className="flex-1" />
        {rest.length > 0 ? (
          <button
            type="button"
            aria-expanded={open}
            onClick={() => setOpen(!open)}
            className="flex h-9 min-w-9 items-center justify-center rounded-full border border-main bg-card px-2.5 text-sm font-medium tabular-nums shadow-md hover:border-foreground/20"
          >
            {open ? "×" : `+${rest.length}`}
          </button>
        ) : null}
      </div>
    </div>
  )
}

/** B: the capsules stack like a deck behind the first one; a click fans them out. */
function VariantB({ shown, onOpen }: { shown: Install[]; onOpen: (id: string) => void }) {
  const [open, setOpen] = useState(false)
  const [first, ...rest] = shown
  if (open || rest.length === 0)
    return (
      <div className="fixed bottom-4 left-1/2 z-40 flex -translate-x-1/2 flex-col items-center gap-2">
        {shown.map((i) => (
          <Capsule key={i.id} install={i} onOpen={() => onOpen(i.id)} />
        ))}
        {rest.length > 0 ? (
          <button type="button" onClick={() => setOpen(false)} className="text-xs text-muted-foreground hover:text-foreground">
            收合
          </button>
        ) : null}
      </div>
    )
  return (
    <button
      type="button"
      onClick={() => setOpen(true)}
      className="fixed bottom-4 left-1/2 z-40 isolate -translate-x-1/2"
      aria-label={`${shown.length}`}
    >
      {rest.slice(0, 2).map((i, n) => (
        <span
          key={i.id}
          aria-hidden="true"
          className="absolute inset-x-0 h-9 rounded-full border border-foreground/15 bg-card shadow-sm"
          style={{ bottom: `${(n + 1) * 7}px`, transform: `scale(${1 - (n + 1) * 0.06})`, zIndex: -1 - n }}
        />
      ))}
      <span className="pointer-events-none block">
        <Capsule install={first} onOpen={() => {}} className="pr-2" />
      </span>
      <span className="absolute -top-2 -right-2 flex size-5 items-center justify-center rounded-full bg-foreground text-[11px] font-medium text-background tabular-nums">
        {shown.length}
      </span>
    </button>
  )
}

/** C: one summary capsule for all of them; it opens a panel with a bar per install. */
function VariantC({ shown, onOpen }: { shown: Install[]; onOpen: (id: string) => void }) {
  const [open, setOpen] = useState(false)
  const running = shown.filter((i) => i.running)
  const all = shown.reduce((sum, i) => sum + ratio(i), 0) / shown.length
  const failed = shown.some((i) => !i.running && !i.plan?.done)
  return (
    <div className="fixed bottom-4 left-1/2 z-40 flex w-80 -translate-x-1/2 flex-col items-stretch gap-2">
      {open ? (
        <ul className="flex flex-col gap-1 rounded-2xl border border-main bg-card p-2 shadow-lg">
          {shown.map((i) => (
            <li key={i.id}>
              <button type="button" onClick={() => onOpen(i.id)} className="flex w-full flex-col gap-1.5 rounded-lg px-2.5 py-2 text-left text-sm hover:bg-muted">
                <span className="flex items-center gap-2">
                  <StatusDot health={healthOf(i)} />
                  <span className="font-medium" translate="no">{i.name}</span>
                  <Row install={i} />
                </span>
                <span className="h-1 overflow-hidden rounded-full bg-muted">
                  <span className={cn("block h-full rounded-full", i.running ? "bg-progress" : i.plan?.done ? "bg-ok" : "bg-fail")} style={{ width: `${ratio(i) * 100}%` }} />
                </span>
              </button>
            </li>
          ))}
        </ul>
      ) : null}
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="relative mx-auto flex h-9 items-center gap-2 overflow-hidden rounded-full border border-main bg-card px-3.5 text-sm shadow-md hover:border-foreground/20"
      >
        <span aria-hidden="true" className="absolute inset-y-0 left-0 bg-progress/35" style={{ width: `${all * 100}%` }} />
        <StatusDot health={failed ? "fail" : running.length ? "progress" : "ok"} className="relative" />
        <span className="relative font-medium">
          {running.length ? `${running.length} 個元件安裝中` : "安裝完成"}
        </span>
        <span className="relative text-muted-foreground">{open ? "收合" : "查看"}</span>
      </button>
    </div>
  )
}

function Row({ install }: { install: Install }) {
  return <span className="ml-auto text-muted-foreground tabular-nums">{useState_(install)}</span>
}

const VARIANTS = { A: VariantA, B: VariantB, C: VariantC } as const
const NAMES = { A: "膠囊 + +N", B: "疊卡", C: "總覽膠囊" } as const
type Key = keyof typeof VARIANTS

export function InstallIndicatorPrototype({ opened, onOpen }: Props) {
  const real = installs.useValue()
  const [variant, setVariant] = useState<Key>(() => (prototypeVariant() as Key) in VARIANTS ? (prototypeVariant() as Key) : "A")
  const go = (delta: number) => {
    const keys = Object.keys(VARIANTS) as Key[]
    const next = keys[(keys.indexOf(variant) + delta + keys.length) % keys.length]
    const url = new URL(window.location.href)
    url.searchParams.set("variant", next)
    window.history.replaceState(null, "", url)
    setVariant(next)
  }
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if ((e.target as HTMLElement).closest("input,textarea,[contenteditable]")) return
      if (e.key === "ArrowLeft") go(-1)
      if (e.key === "ArrowRight") go(1)
    }
    window.addEventListener("keydown", key)
    return () => window.removeEventListener("keydown", key)
  })
  const list = real.length === 0 && new URLSearchParams(window.location.search).has("mock") ? MOCKS : real
  const shown = list.filter((i) => i.id !== opened)
  const Variant = VARIANTS[variant]
  return (
    <>
      {shown.length > 0 ? <Variant shown={shown} onOpen={onOpen} /> : null}
      <div className="fixed top-16 right-4 z-50 flex items-center gap-1 rounded-full bg-foreground px-1 py-1 text-xs text-background shadow-lg">
        <button type="button" onClick={() => go(-1)} className="rounded-full px-2 py-1 hover:bg-background/15">←</button>
        <span className="px-1">{variant} · {NAMES[variant]}</span>
        <button type="button" onClick={() => go(1)} className="rounded-full px-2 py-1 hover:bg-background/15">→</button>
      </div>
    </>
  )
}
