// Colours the web decides by itself: a group's, from its members, and a log line's, from the level
// it names. How a thing stands comes from the server.
import { healthRank, type Health } from "@/model/service"

/** The worst of several; `ok` for none. */
export function worstOf(healths: Iterable<Health>): Health {
  let worst: Health = "ok"
  for (const health of healths) if (healthRank[health] < healthRank[worst]) worst = health
  return worst
}

export const logTone = {
  error: "fail",
  warn: "warn",
  info: undefined,
  debug: undefined,
} as const
