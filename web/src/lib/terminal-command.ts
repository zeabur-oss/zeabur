import type { Schemas } from "@/api/client"
import { store } from "@/lib/stores"

/** A terminal that Zeabur did not open: the command that opens it, for the person to run. */
export type TerminalCommand = Extract<Schemas.TerminalOpened, { type: "command" }> & {
  /** What it opens in: a replica, a database or a server. */
  place: string
  /** It is a root shell on a server, whose pod stays. */
  server: boolean
}

export const terminalCommand = store<TerminalCommand | null>(null)

/** The terminals that are being opened outside the page, by `openingKey`. */
export const openingTerminals = store<string[]>([])

export function openingKey(terminal: Schemas.OpenTerminal) {
  switch (terminal.op) {
    case "container":
      return `container/${terminal.pod}`
    case "database":
      return `database/${terminal.name}`
    case "server":
      return `server/${terminal.node}`
  }
}
