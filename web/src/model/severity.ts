// How loud each state is, by one rule (zeabur-notes, "Severity colours"): red when it is not
// doing its job and will not recover without someone acting, amber when it still serves but needs
// attention, progress while it is on its way. A service's own health comes from the server
// (`crates/zeabur-graph/src/health.rs`) by the same rule. A row has one mark: pill and dot share
// the tone.
import { healthRank, type Health } from "@/model/service"

export const severity = {
  unreachable: "fail",
  certificateFailed: "fail",
  errorLine: "fail",

  warningEvent: "warn",
  dnsElsewhere: "warn",
  dnsMissing: "warn",
  warningLine: "warn",

  issuingCertificate: "progress",
} as const satisfies Record<string, Health>

/** The worst of several; `ok` for none. */
export function worstOf(healths: Iterable<Health>): Health {
  let worst: Health = "ok"
  for (const health of healths) if (healthRank[health] < healthRank[worst]) worst = health
  return worst
}

/** Whether people reach a domain, as Overview and Networking say it. */
export const reachHealth = {
  reachable: "ok",
  unreachable: severity.unreachable,
  unknown: "idle",
  invalid: severity.unreachable,
  elsewhere: severity.dnsElsewhere,
  issuing: severity.issuingCertificate,
} as const satisfies Record<string, Health>

/** A log line by the level it names. */
export const logTone = {
  error: severity.errorLine,
  warn: severity.warningLine,
  info: undefined,
  debug: undefined,
} as const
