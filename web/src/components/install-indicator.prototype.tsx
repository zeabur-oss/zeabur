// PROTOTYPE, throw away. Four ways for the install list to fold into its capsule, switched with
// ?variant=A|B|C|D; ?mock adds fake installs; "Slow" plays every motion five times slower.
import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react"
import CaretUpIcon from "~icons/ph/caret-up"

import { bar, doneShare, fill, healthOf, stateOf } from "@/components/install-indicator"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { type Install, installs } from "@/lib/installs"
import { cn } from "@/lib/utils"
import type { Health } from "@/model/service"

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

const EASE = "cubic-bezier(0.22, 1, 0.36, 1)"
const LIST_W = 320
const ROW_H = 52
const GAP = 4

export const prototypeVariant = () => new URLSearchParams(window.location.search).get("variant")

type V = { shown: Install[]; onOpen: (id: string) => void; d: number }

function useSummary(shown: Install[]) {
  const t = useT()
  const running = shown.filter((i) => i.running)
  const stopped = shown.some((i) => healthOf(i) === "fail")
  const health: Health = stopped ? "fail" : running.length ? "progress" : "ok"
  const text =
    running.length === 0
      ? t(stopped ? "components.someStopped" : "components.allDone")
      : t("components.installingCount", running.length)
  const share = shown.reduce((sum, i) => sum + doneShare(i), 0) / shown.length
  return { health, text, share }
}

/** The capsule's own face: fill, dot, words, caret. */
function Face({ shown, open, d }: { shown: Install[]; open: boolean; d: number }) {
  const { health, text, share } = useSummary(shown)
  return (
    <>
      <span aria-hidden="true" className={cn("absolute inset-y-0 left-0", fill[health])} style={{ width: `${share * 100}%` }} />
      <StatusDot health={health} className="relative" />
      <span className="relative font-medium whitespace-nowrap">{text}</span>
      <CaretUpIcon
        aria-hidden="true"
        className="relative size-3.5 text-muted-foreground"
        style={{ rotate: open ? "180deg" : "0deg", transition: `rotate ${d}ms ${EASE}` }}
      />
    </>
  )
}

function Row({ install, onOpen, style, className }: { install: Install; onOpen: () => void; style?: CSSProperties; className?: string }) {
  const t = useT()
  return (
    <button
      type="button"
      onClick={onOpen}
      style={style}
      className={cn("flex w-full flex-col justify-center gap-1.5 rounded-xl px-3 text-left text-sm hover:bg-muted", className)}
    >
      <span className="flex w-full items-center gap-2">
        <StatusDot health={healthOf(install)} />
        <span className="truncate font-medium" translate="no">{install.name}</span>
        <span className="ml-auto shrink-0 text-muted-foreground tabular-nums">{stateOf(t, install, true)}</span>
      </span>
      <span className="h-1 w-full overflow-hidden rounded-full bg-muted">
        <span className={cn("block h-full rounded-full", bar[healthOf(install)])} style={{ width: `${doneShare(install) * 100}%` }} />
      </span>
    </button>
  )
}

/** The capsule's width when closed, measured once from its face. */
function useCapsuleWidth(shown: Install[]) {
  const ref = useRef<HTMLSpanElement>(null)
  const [width, setWidth] = useState(180)
  useLayoutEffect(() => {
    if (ref.current) setWidth(ref.current.offsetWidth)
  }, [shown])
  const probe = (
    <span ref={ref} aria-hidden="true" className="invisible absolute flex h-9 items-center gap-2 px-3.5 text-sm">
      <Face shown={shown} open={false} d={0} />
    </span>
  )
  return { width, probe }
}

/** A: morph. One surface: the capsule grows into the card and shrinks back; the rows fade out first. */
function Morph({ shown, onOpen, d }: V) {
  const [open, setOpen] = useState(false)
  const { width, probe } = useCapsuleWidth(shown)
  const listH = shown.length * ROW_H + (shown.length - 1) * GAP + 16
  return (
    <div
      className="pointer-events-auto relative overflow-hidden border border-main bg-card shadow-lg"
      style={{
        width: open ? LIST_W : width,
        height: open ? listH + 36 : 36,
        borderRadius: 18,
        transition: `width ${d}ms ${EASE}, height ${d}ms ${EASE}`,
      }}
    >
      {probe}
      <div
        className="absolute left-1/2 flex flex-col p-2"
        style={{
          width: LIST_W,
          bottom: 36,
          gap: GAP,
          translate: "-50% 0",
          opacity: open ? 1 : 0,
          transition: open ? `opacity ${d * 0.5}ms ${d * 0.4}ms` : `opacity ${d * 0.3}ms`,
        }}
      >
        {shown.map((i) => (
          <Row key={i.id} install={i} onOpen={() => onOpen(i.id)} style={{ height: ROW_H }} />
        ))}
      </div>
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="absolute inset-x-0 bottom-0 flex h-9 items-center justify-center gap-2 overflow-hidden px-3.5 text-sm"
      >
        <Face shown={shown} open={open} d={d} />
      </button>
    </div>
  )
}

/** B: stack. Each row is its own card; closed, they stack behind the capsule like a deck. */
function Stack({ shown, onOpen, d }: V) {
  const [open, setOpen] = useState(false)
  const { width, probe } = useCapsuleWidth(shown)
  const rows = [...shown].reverse()
  return (
    <div className="relative flex justify-center" style={{ width: LIST_W, height: 36 }}>
      {probe}
      {rows.map((install, i) => {
        const closedScale = (width / LIST_W) * (1 - (i + 1) * 0.06)
        const style: CSSProperties = {
          position: "absolute",
          bottom: 0,
          width: LIST_W,
          height: ROW_H,
          zIndex: -1 - i,
          transformOrigin: "bottom center",
          translate: open ? `0 ${-(i + 1) * (ROW_H + 6) + 8}px` : `0 ${-(i + 1) * 5 - (ROW_H - 36) / 2}px`,
          scale: open ? "1" : `${closedScale} ${(36 / ROW_H) * (1 - (i + 1) * 0.06)}`,
          opacity: open || i < 2 ? 1 : 0,
          transition: `translate ${d}ms ${EASE}, scale ${d}ms ${EASE}, opacity ${d * 0.5}ms`,
          transitionDelay: `${(open ? i : rows.length - 1 - i) * d * 0.08}ms`,
        }
        return (
          <div key={install.id} style={style} className="pointer-events-auto rounded-2xl border border-main bg-card shadow-md">
            <div style={{ opacity: open ? 1 : 0, transition: `opacity ${d * 0.4}ms ${open ? d * 0.4 : 0}ms` }}>
              <Row install={install} onOpen={() => onOpen(install.id)} style={{ height: ROW_H - 2 }} />
            </div>
          </div>
        )
      })}
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="pointer-events-auto relative flex h-9 items-center gap-2 overflow-hidden rounded-full border border-main bg-card px-3.5 text-sm shadow-md"
      >
        <Face shown={shown} open={open} d={d} />
      </button>
    </div>
  )
}

/** C: genie. The card shrinks into the capsule's spot, narrowing to its width, rows fading first. */
function Genie({ shown, onOpen, d }: V) {
  const [open, setOpen] = useState(false)
  const { width, probe } = useCapsuleWidth(shown)
  const listH = shown.length * ROW_H + (shown.length - 1) * GAP + 16
  return (
    <div className="relative flex justify-center" style={{ width: LIST_W }}>
      {probe}
      <div
        className="pointer-events-auto absolute flex flex-col overflow-hidden border border-main bg-card p-2 shadow-lg"
        style={{
          bottom: 44,
          width: LIST_W,
          gap: GAP,
          transformOrigin: "bottom center",
          borderRadius: open ? 16 : 40,
          translate: open ? "0 0" : "0 44px",
          scale: open ? "1" : `${width / LIST_W} ${36 / listH}`,
          opacity: open ? 1 : 0,
          transition: `translate ${d}ms ${EASE}, scale ${d}ms ${EASE}, border-radius ${d}ms ${EASE}, opacity ${open ? d * 0.3 : d * 0.25}ms ${open ? 0 : d * 0.75}ms`,
          pointerEvents: open ? "auto" : "none",
        }}
      >
        <div className="flex flex-col" style={{ gap: GAP, opacity: open ? 1 : 0, transition: `opacity ${d * 0.35}ms ${open ? d * 0.45 : 0}ms` }}>
          {shown.map((i) => (
            <Row key={i.id} install={i} onOpen={() => onOpen(i.id)} style={{ height: ROW_H }} />
          ))}
        </div>
      </div>
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="pointer-events-auto relative flex h-9 items-center gap-2 overflow-hidden rounded-full border border-main bg-card px-3.5 text-sm shadow-md"
      >
        <Face shown={shown} open={open} d={d} />
      </button>
    </div>
  )
}

/** D: drain. The rows drop one by one into the capsule, nearest first; the card fades behind them. */
function Drain({ shown, onOpen, d }: V) {
  const [open, setOpen] = useState(false)
  const n = shown.length
  return (
    <div className="relative flex justify-center" style={{ width: LIST_W }}>
      <div
        className="pointer-events-none absolute rounded-2xl border border-main bg-card shadow-lg"
        style={{
          bottom: 44,
          width: LIST_W,
          height: n * ROW_H + (n - 1) * GAP + 16,
          transformOrigin: "bottom center",
          opacity: open ? 1 : 0,
          scale: open ? "1" : "0.9 0.6",
          translate: open ? "0 0" : "0 30px",
          transition: `opacity ${d * 0.6}ms ${open ? 0 : d * 0.4}ms, scale ${d}ms ${EASE} ${open ? 0 : d * 0.2}ms, translate ${d}ms ${EASE} ${open ? 0 : d * 0.2}ms`,
        }}
      />
      <div className="absolute flex flex-col p-2" style={{ bottom: 44, width: LIST_W, gap: GAP }}>
        {shown.map((install, i) => {
          const fromBottom = n - 1 - i
          const drop = (fromBottom + 1) * (ROW_H + GAP) + 8
          return (
            <Row
              key={install.id}
              install={install}
              onOpen={() => onOpen(install.id)}
              className={open ? "pointer-events-auto" : "pointer-events-none"}
              style={{
                height: ROW_H,
                transformOrigin: "bottom center",
                translate: open ? "0 0" : `0 ${drop}px`,
                scale: open ? "1" : "0.5",
                opacity: open ? 1 : 0,
                transition: `translate ${d}ms ${EASE}, scale ${d}ms ${EASE}, opacity ${d * 0.6}ms`,
                transitionDelay: `${(open ? fromBottom : fromBottom) * d * 0.1}ms`,
              }}
            />
          )
        })}
      </div>
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="pointer-events-auto relative flex h-9 items-center gap-2 overflow-hidden rounded-full border border-main bg-card px-3.5 text-sm shadow-md"
      >
        <Face shown={shown} open={open} d={d} />
      </button>
    </div>
  )
}

const VARIANTS = { A: Morph, B: Stack, C: Genie, D: Drain } as const
const NAMES = { A: "變形", B: "疊卡", C: "縮回", D: "落入" } as const
type Key = keyof typeof VARIANTS
const keys = Object.keys(VARIANTS) as Key[]

export function InstallIndicatorPrototype({ onOpen }: { onOpen: (id: string) => void }) {
  const real = installs.useValue()
  const param = new URLSearchParams(window.location.search)
  const [variant, setVariant] = useState<Key>(() => (keys.includes(param.get("variant") as Key) ? (param.get("variant") as Key) : "A"))
  const [slow, setSlow] = useState(param.has("slow"))
  const go = (delta: number) => {
    const next = keys[(keys.indexOf(variant) + delta + keys.length) % keys.length]
    const url = new URL(window.location.href)
    url.searchParams.set("variant", next)
    window.history.replaceState(null, "", url)
    setVariant(next)
  }
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.target instanceof Element && e.target.closest("input,textarea,[contenteditable]")) return
      if (e.key === "ArrowLeft") go(-1)
      if (e.key === "ArrowRight") go(1)
    }
    window.addEventListener("keydown", key)
    return () => window.removeEventListener("keydown", key)
  })
  const shown = real.length === 0 && param.has("mock") ? MOCKS : real
  const Variant = VARIANTS[variant]
  const bottom: ReactNode =
    shown.length > 1 ? (
      <div className="pointer-events-none fixed bottom-4 left-1/2 z-40 -translate-x-1/2">
        <Variant key={variant} shown={shown} onOpen={onOpen} d={slow ? 1500 : 300} />
      </div>
    ) : null
  return (
    <>
      {bottom}
      <div className="fixed top-16 right-4 z-50 flex items-center gap-1 rounded-full bg-foreground px-1 py-1 text-xs text-background shadow-lg">
        <button type="button" onClick={() => go(-1)} className="rounded-full px-2 py-1 hover:bg-background/15">←</button>
        <span className="px-1">{variant} · {NAMES[variant]}</span>
        <button type="button" onClick={() => go(1)} className="rounded-full px-2 py-1 hover:bg-background/15">→</button>
        <button type="button" onClick={() => setSlow(!slow)} className={cn("rounded-full px-2 py-1", slow ? "bg-background/25" : "hover:bg-background/15")}>慢速</button>
      </div>
    </>
  )
}
