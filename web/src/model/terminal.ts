// Protocol: crates/zeabur-api/src/pods/exec.rs.
import * as z from "zod/mini"

import { isStatus, type Problem, type Schemas } from "@/api/client"
import { getOpenClusterToolsTerminalUrl, getOpenToolsTerminalUrl } from "@/api/zeabur"

const offForAdmin = { title: "tools.offAdmin", text: "tools.turnOn" } as const
const offForMember = { title: "tools.off", text: "tools.askAdmin" } as const

/** Only a confirmed refusal closes the launcher. Starting checks again. `offered`: the terminal is
 * listed, also when an administrator turned it off, so that whoever looks for it learns why. */
export function toolsLauncher(
  tools: Pick<Schemas.ToolsStatus, "available" | "unavailable"> | undefined,
  error: unknown,
  admin = false,
) {
  if (isStatus(error, 403))
    return { ready: false, offered: false, notice: { title: "tools.denied" } } as const
  if (tools?.unavailable === "disabled-by-admin")
    return { ready: false, offered: true, notice: admin ? offForAdmin : offForMember } as const
  const ready = !!error || tools?.available === true || tools?.unavailable === "unavailable"
  return { ready, offered: ready }
}

export type ServerFrame = Schemas.ServerFrame
export type ClientFrame = Schemas.ClientFrame

// Any other close without an `exit` or `error` frame first is a lost connection.
const closeIdle = 4001

export type TerminalState =
  | { phase: "connecting" }
  | { phase: "open"; container: string }
  | {
      phase: "exited"
      code?: number
      reason?: Schemas.ExitReason
      message?: string
    }
  | { phase: "error"; problem: Problem }
  | { phase: "closed"; why: "idle" | "lost" }

export type TerminalEvent =
  | { type: "connect" }
  | { type: "frame"; frame: ServerFrame }
  | { type: "close"; code: number }

export function nextState(state: TerminalState, event: TerminalEvent): TerminalState {
  if (event.type === "connect") return { phase: "connecting" }
  if (event.type === "frame") {
    const frame = event.frame
    switch (frame.type) {
      case "ready":
        return { phase: "open", container: frame.container }
      case "exit":
        return {
          phase: "exited",
          code: frame.code ?? undefined,
          reason: frame.reason ?? undefined,
          message: frame.message ?? undefined,
        }
      case "error":
        return { phase: "error", problem: frame.problem }
    }
  }
  if (state.phase === "exited" || state.phase === "error") return state
  if (event.code === closeIdle) return { phase: "closed", why: "idle" }
  return { phase: "closed", why: "lost" }
}

// The schema checks only `type`. The server defines the rest of `ServerFrame`.
const knownFrame = z.looseObject({ type: z.enum(["ready", "exit", "error"]) })

/** `undefined` for an unknown frame: the protocol lets either side add frames. */
export function parseFrame(text: string): ServerFrame | undefined {
  try {
    const frame = knownFrame.safeParse(JSON.parse(text))
    return frame.success ? (frame.data as ServerFrame) : undefined
  } catch {
    return undefined
  }
}

export function terminalUrl(
  location: Pick<Location, "protocol" | "host">,
  project: string,
  pod: string,
  container: string | undefined,
  command: string[] = [],
): string {
  const scheme = location.protocol === "https:" ? "wss:" : "ws:"
  const params = new URLSearchParams(container ? { container } : {})
  for (const arg of command) params.append("command", arg)
  const query = params.size > 0 ? `?${params}` : ""
  return `${scheme}//${location.host}/api/v1/projects/${encodeURIComponent(project)}/pods/${encodeURIComponent(pod)}/exec${query}`
}

/** A tools pod's terminal: the project's, or the whole cluster's without a project. */
export function toolsTerminalUrl(
  location: Pick<Location, "protocol" | "host">,
  project: string | undefined,
  name: string,
  /** Opens this server's own shell instead of the pod's. */
  server?: string,
): string {
  const scheme = location.protocol === "https:" ? "wss:" : "ws:"
  const path =
    project === undefined
      ? getOpenClusterToolsTerminalUrl(name, { node: server })
      : getOpenToolsTerminalUrl(project, name)
  return `${scheme}//${location.host}${path}`
}
