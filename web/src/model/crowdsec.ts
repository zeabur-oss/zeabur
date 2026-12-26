// What CrowdSec's state says in one line, and its scenarios in plain words.
import type { Schemas } from "@/api/client"

type CrowdSec = Schemas.CrowdSec

/** The first step that keeps it from protecting, else that it does. */
export function standingOf({ reading, blocking, decisions }: CrowdSec) {
  if (!decisions) return "noDecisions"
  if (reading.state === "stopped") return "notReading"
  if (reading.state === "notUnderstood") return "notUnderstood"
  if (blocking.state === "stopped") return "notBlocking"
  if (blocking.state === "off") return "recording"
  if (reading.state === "unknown" || blocking.state === "unknown") return "unread"
  if (reading.state === "waiting") return "noVisits"
  if (blocking.state === "waiting") return "notAsked"
  return "works"
}
export type Standing = ReturnType<typeof standingOf>

/** CrowdSec's HTTP scenarios, by what the name says. */
const REASONS = [
  [/cve|log4j|spring4shell|thinkphp|vpatch|exploit/i, "exploit"],
  [/[-_]bf\b|[-_]bf[-_]|bruteforce|enum/i, "passwords"],
  [/sqli|xss|path-traversal|open-proxy|backdoor|webshell/i, "attack"],
  [/probing|crawl|sensitive-files|scan/i, "probing"],
  [/user-?agent|bad-ua/i, "tool"],
  [/ddos|dos\b/i, "flood"],
] as const
export type Reason = (typeof REASONS)[number][1]

/** Undefined for a scenario Zeabur has no words for, such as one of the person's own. */
export const attackReason = (scenario: string): Reason | undefined =>
  REASONS.find(([pattern]) => pattern.test(scenario))?.[1]
