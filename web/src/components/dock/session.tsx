// Protocol: crates/zeabur-api/src/pods/exec.rs and crates/zeabur-api/src/tools.rs.
import { useQuery } from "@tanstack/react-query"
import { FitAddon } from "@xterm/addon-fit"
import { Terminal, type ITheme } from "@xterm/xterm"
import "@xterm/xterm/css/xterm.css"
import {
  useEffect,
  useLayoutEffect,
  useReducer,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"

import type { Problem } from "@/api/client"
import { terminalAccessQuery } from "@/api/queries"
import { Controls } from "@/components/dock/controls"
import { Problem as ProblemNotice } from "@/components/problem"
import { Refused } from "@/components/refused"
import { YamlBlock } from "@/components/yaml"
import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import { isRefusal } from "@/model/problem"
import {
  nextState,
  parseFrame,
  type ClientFrame,
  type TerminalEvent,
  type TerminalState,
} from "@/model/terminal"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

/**
 * One terminal: its screen lives as long as the tab, and a reconnect opens a new connection on the
 * same screen, so what was printed stays.
 */
export function Session({
  url,
  attempt,
  project,
  shown,
  focus,
  debug = false,
  toolbar,
  noShell,
  ended,
  grant = true,
  input,
  onTyped,
  onReconnect,
}: {
  url: string
  /** A new number reconnects. */
  attempt: number
  project: string
  /** Its tab is the one shown and the dock is open. */
  shown: boolean
  /** Bumped when the shown terminal should take the keyboard. */
  focus: number
  debug?: boolean
  toolbar?: ReactNode
  noShell?: ReactNode
  /** Shown once the shell has ended or closed, in place of reconnecting. */
  ended?: ReactNode
  /** A refusal to exec offers a Role that grants it. */
  grant?: boolean
  /** Typed once when the shell is open, as if the person had typed it; then `onTyped` clears it. */
  input?: string
  onTyped?: () => void
  onReconnect: () => void
}) {
  const t = useT()
  const host = useRef<HTMLDivElement>(null)
  const cover = useRef<HTMLDivElement>(null)
  const terminal = useScreen(host)
  const [state, dispatch] = useReducer(nextState, { phase: "connecting" })
  const visible = useRef(shown)
  visible.current = shown

  useEffect(() => {
    if (!terminal) return
    dispatch({ type: "connect" })
    return relay(terminal, url, (event) => {
      dispatch(event)
      if (isReady(event) && visible.current) terminal.focus()
    })
  }, [terminal, url, attempt])

  useTyped(terminal, state.phase === "open", input, onTyped)

  const live = state.phase === "connecting" || state.phase === "open"
  const { hidden, over } = screenShown(state, noShell !== undefined, ended !== undefined)

  const why = hidden ? whyHidden(state, t) : undefined

  useKeyboard({ host, cover, terminal, shown, hidden, focus })

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <Controls shown={shown}>
        <Status state={state} debug={debug} why={why} />
        {toolbar}
        <Reconnect state={state} onReconnect={onReconnect} />
      </Controls>
      {hidden ? (
        <div
          ref={cover}
          role="group"
          tabIndex={-1}
          aria-label={why}
          className="flex min-h-0 flex-1 flex-col outline-none"
        >
          <NotOpened state={state} project={project} grant={grant} noShell={noShell} />
        </div>
      ) : null}
      <div
        ref={host}
        role="group"
        tabIndex={-1}
        aria-label={t("terminal.label")}
        aria-disabled={!live}
        className={cn("min-h-0 flex-1 px-4 py-3 font-mono outline-none", hidden && "hidden")}
      />
      {over ? ended : <Over state={state} hidden={hidden} onReconnect={onReconnect} />}
    </div>
  )
}

/** Keeps the keyboard in the shown tab: on its screen, or on what stands in for the screen. */
function useKeyboard({
  host,
  cover,
  terminal,
  shown,
  hidden,
  focus,
}: {
  host: RefObject<HTMLDivElement | null>
  cover: RefObject<HTMLDivElement | null>
  terminal: Terminal | undefined
  shown: boolean
  hidden: boolean
  focus: number
}) {
  useEffect(() => {
    if (!shown) return
    const frame = requestAnimationFrame(() => {
      ;(cover.current ?? terminal ?? host.current)?.focus()
    })
    return () => cancelAnimationFrame(frame)
  }, [shown, focus, terminal, host, cover])

  // Hiding the screen would drop the keyboard to the top of the page.
  useLayoutEffect(() => {
    if (hidden && host.current?.contains(document.activeElement)) cover.current?.focus()
  }, [hidden, host, cover])
}

/** The terminal drawn in `host`, for as long as the tab lives. */
function useScreen(host: RefObject<HTMLDivElement | null>) {
  const [terminal, setTerminal] = useState<Terminal>()
  useEffect(() => {
    const element = host.current
    if (!element) return
    let disposed = false
    let teardown = () => {}
    const fontSize = 13
    const fontFamily = getComputedStyle(element).fontFamily
    // xterm.js measures a cell once; wait for JetBrains Mono so the grid fits the glyphs.
    void document.fonts
      .load(`${fontSize}px ${fontFamily}`)
      .catch(() => [])
      .then(() => {
        if (disposed) return
        const [created, dispose] = screen(element, { fontSize, fontFamily })
        teardown = dispose
        setTerminal(created)
      })
    return () => {
      disposed = true
      teardown()
    }
  }, [host])
  return terminal
}

function Reconnect({ state, onReconnect }: { state: TerminalState; onReconnect: () => void }) {
  const t = useT()
  // Once a shell is over, the bar under its screen has Reopen.
  if (state.phase === "exited" || state.phase === "closed") return null
  return (
    <Tooltip content={t("terminal.reconnect")}>
      <Button
        variant="muted"
        size="icon-xs"
        aria-label={t("terminal.reconnect")}
        onClick={onReconnect}
        disabled={state.phase === "connecting"}
      >
        <ArrowClockwiseIcon aria-hidden="true" />
      </Button>
    </Tooltip>
  )
}

function screenShown(state: TerminalState, noShell: boolean, ended: boolean) {
  const notFound = state.phase === "exited" && state.reason === "command-not-found"
  return {
    // Hidden, not unmounted: the screen lives in this element until the tab closes.
    hidden: state.phase === "error" || (noShell && notFound),
    over: ended && (state.phase === "closed" || (state.phase === "exited" && !notFound)),
  }
}

function useTyped(
  terminal: Terminal | undefined,
  open: boolean,
  text: string | undefined,
  onTyped: (() => void) | undefined,
) {
  useEffect(() => {
    if (!terminal || !open || text === undefined) return
    terminal.input(text)
    onTyped?.()
    // oxlint-disable-next-line react-hooks/exhaustive-deps -- onTyped is a new function each render
  }, [terminal, open, text])
}

/** Said to a screen reader as it changes; on screen only what the terminal does not show itself. */
function Status({ state, debug, why }: { state: TerminalState; debug: boolean; why?: string }) {
  const t = useT()
  const inDebug = debug && state.phase === "open"
  return (
    // Not an output: Orca 50 stays silent when the text of a status changes.
    <span
      aria-live="polite"
      className={cn(
        "truncate px-1 text-xs text-secondary",
        inDebug ? "max-sm:sr-only" : state.phase !== "connecting" && "sr-only",
      )}
    >
      {inDebug ? t("terminal.debugOpen") : (why ?? statusText(state, t))}
    </span>
  )
}

function statusText(state: TerminalState, t: ReturnType<typeof useT>): ReactNode {
  switch (state.phase) {
    case "connecting":
      return t("terminal.connecting")
    case "open":
      return t("terminal.open")
    case "error":
      return null
    default:
      return overText(state, t)
  }
}

const isReady = (event: TerminalEvent) => event.type === "frame" && event.frame.type === "ready"

const whyHidden = (state: TerminalState, t: ReturnType<typeof useT>) =>
  t(state.phase === "error" ? "terminal.notOpened" : "terminal.noShell")

/** Why no terminal opened, in place of its screen. */
function NotOpened({
  state,
  project,
  grant,
  noShell,
}: {
  state: TerminalState
  project: string
  grant: boolean
  noShell: ReactNode
}) {
  if (state.phase !== "error") return noShell
  return <Failed problem={state.problem} project={project} grant={grant} />
}

function Failed({
  problem,
  project,
  grant,
}: {
  problem: Problem
  project: string
  grant: boolean
}) {
  const t = useT()
  const refused = isRefusal(problem)
  const exec = grant && refused && problem.denied?.resource === "pods/exec"
  const access = useQuery({ ...terminalAccessQuery(project), enabled: exec })
  return (
    <div className="min-h-0 flex-1 overflow-y-auto p-4">
      <div className="mx-auto flex max-w-2xl flex-col gap-3">
        {refused ? (
          <Refused refusal={problem} what={t("refused.terminal")}>
            {exec ? (
              <>
                <p className="text-sm text-secondary">{t("terminal.rbac")}</p>
                <YamlBlock yaml={access.data?.yaml ?? ""} label={t("terminal.roleLabel")} />
              </>
            ) : null}
          </Refused>
        ) : (
          <ProblemNotice problem={problem} />
        )}
      </div>
    </div>
  )
}

/** The line under a screen whose shell is over: why, and what to do. */
export function EndedBar({ children, action }: { children: ReactNode; action?: ReactNode }) {
  return (
    <div className="flex min-h-control-lg shrink-0 flex-wrap items-center gap-x-3 gap-y-2 border-t border-main bg-muted px-4 py-1.5">
      <p className="min-w-0 flex-1 text-sm">{children}</p>
      {action}
    </div>
  )
}

function Over({
  state,
  hidden,
  onReconnect,
}: {
  state: TerminalState
  hidden: boolean
  onReconnect: () => void
}) {
  const t = useT()
  if (hidden || (state.phase !== "exited" && state.phase !== "closed")) return null
  return (
    <EndedBar
      action={
        <Button size="sm" variant="outline" onClick={onReconnect}>
          {t("tools.reopen")}
        </Button>
      }
    >
      {overText(state, t)}
    </EndedBar>
  )
}

function overText(
  state: Extract<TerminalState, { phase: "exited" | "closed" }>,
  t: ReturnType<typeof useT>,
): ReactNode {
  if (state.phase === "closed") return t(`terminal.${state.why}`)
  if (state.reason === "failed")
    return (
      <>
        {t("terminal.failed")} {state.message ? <span translate="no">{state.message}</span> : null}
      </>
    )
  return state.code === undefined ? t("terminal.ended") : t("terminal.exited", state.code)
}

/** The screen, sized to its element while it has a size: a hidden tab keeps its columns. */
function screen(
  element: HTMLElement,
  font: { fontSize: number; fontFamily: string },
): [Terminal, () => void] {
  const terminal = new Terminal({
    ...font,
    cursorBlink: true,
    screenReaderMode: true,
    theme: themeFromTokens(),
  })
  const fit = new FitAddon()
  terminal.loadAddon(fit)
  terminal.open(element)
  const refit = () => {
    if (element.clientWidth > 0 && element.clientHeight > 0) fit.fit()
  }
  refit()
  const sizes = new ResizeObserver(refit)
  sizes.observe(element)
  const themes = new MutationObserver(() => {
    terminal.options.theme = themeFromTokens()
  })
  themes.observe(document.documentElement, { attributes: true, attributeFilter: ["class"] })
  return [
    terminal,
    () => {
      themes.disconnect()
      sizes.disconnect()
      terminal.dispose()
    },
  ]
}

/** One connection between the screen and the server, until it closes or is replaced. */
function relay(terminal: Terminal, url: string, dispatch: (event: TerminalEvent) => void) {
  const socket = new WebSocket(url)
  socket.binaryType = "arraybuffer"
  const encoder = new TextEncoder()
  let live = false
  let replaced = false
  const send = (frame: ClientFrame) => {
    if (live) socket.send(JSON.stringify(frame))
  }
  const sendSize = () => send({ type: "resize", cols: terminal.cols, rows: terminal.rows })

  socket.addEventListener("message", (event: MessageEvent<string | ArrayBuffer>) => {
    if (typeof event.data !== "string") {
      terminal.write(new Uint8Array(event.data))
      return
    }
    const frame = parseFrame(event.data)
    if (!frame) return
    live = frame.type === "ready"
    if (live) sendSize()
    dispatch({ type: "frame", frame })
  })
  socket.addEventListener("close", (event) => {
    live = false
    if (!replaced) dispatch({ type: "close", code: event.code })
  })
  const typed = terminal.onData((data) => {
    if (live) socket.send(encoder.encode(data))
  })
  const resized = terminal.onResize(sendSize)
  // A reconnect starts on a fresh line under what the last connection printed.
  if (terminal.buffer.active.cursorX > 0) terminal.write("\r\n")
  return () => {
    replaced = true
    typed.dispose()
    resized.dispose()
    socket.close()
  }
}

/** xterm.js parses neither `oklch()` nor `light-dark()`: each token is resolved on an element of the
 * page, then painted on a one-pixel canvas and read back. */
function themeFromTokens(): ITheme {
  const canvas = document.createElement("canvas")
  canvas.width = 1
  canvas.height = 1
  const context = canvas.getContext("2d", { willReadFrequently: true })
  const probe = document.createElement("span")
  probe.hidden = true
  document.body.append(probe)
  const color = (token: string, alpha = 1) => {
    probe.style.color = ""
    probe.style.color = `var(${token})`
    const value = getComputedStyle(probe).color
    if (!context || !value) return undefined
    context.clearRect(0, 0, 1, 1)
    context.fillStyle = value
    context.fillRect(0, 0, 1, 1)
    const [r = 0, g = 0, b = 0, a = 255] = context.getImageData(0, 0, 1, 1).data
    return `rgba(${r}, ${g}, ${b}, ${((a / 255) * alpha).toFixed(3)})`
  }
  const dark = document.documentElement.classList.contains("dark")
  const theme: ITheme = {
    background: color("--card"),
    foreground: color("--foreground"),
    cursor: color("--foreground"),
    cursorAccent: color("--card"),
    selectionBackground: color("--muted-foreground", 0.35),
    black: dark ? color("--muted") : color("--foreground"),
    white: dark ? color("--foreground") : color("--muted-foreground"),
    brightBlack: color("--muted-foreground"),
    brightWhite: color("--foreground"),
    red: color("--fail"),
    green: color("--ok"),
    yellow: color("--warn"),
    blue: color("--progress"),
    brightRed: color("--fail"),
    brightGreen: color("--ok"),
    brightYellow: color("--warn"),
    brightBlue: color("--progress"),
  }
  probe.remove()
  return theme
}
