// Which three numbers come first on the Overview of a service or a store.
export type NumberId =
  | "requests"
  | "errorRate"
  | "responseTime"
  | "waiting"
  | "ready"
  | "restarts"
  | "lastRun"
  | "duration"
  | "nextRun"
  | "storage"
  | "memory"
  | "cpu"

/** `none`: the cluster has no component for it, or the person may not read it. */
type Known<State extends string> = "loading" | "none" | State

export interface NumberFacts {
  of: "service" | "schedule" | "store"
  /** It has a public domain. */
  domain: boolean
  /** `none` also when none was counted. `unread`: the store has them and did not answer. */
  requests: Known<"counted" | "unread">
  /** What the regular check of a domain measured. */
  check: Known<"measured">
  /** What the one request to the site got. */
  site: Known<"answered">
  /** A rule that scales it on a queue. `stopped`: at 0 replicas, where nothing is measured. */
  queue: Known<"measured" | "stopped" | "unmeasured">
  disk: Known<"known">
  /** Memory and CPU from metrics-server. */
  usage: Known<"known">
}

/** A number, or the place of one that is not known yet. */
export type Slot = NumberId | undefined

/** Whether to ask the site itself: only when nothing else tells how fast it answers. */
export const asksSite = ({ domain, requests, check }: NumberFacts) =>
  domain && requests === "none" && check === "none"

/** Memory and CPU, or what is always known when nothing measures them. */
const amountsOr = ({ usage }: NumberFacts, other?: NumberId): Slot[] =>
  usage === "none" ? (other ? [other] : []) : ["memory", "cpu"]

function ofSite(facts: NumberFacts): Slot[] | undefined {
  const { requests, check, site, usage } = facts
  if (requests === "loading") return undefined
  if (requests !== "none") return ["requests", "errorRate", "responseTime"]
  if (check === "loading" || usage === "loading") return undefined
  const rest = amountsOr(facts, "restarts")
  if (check === "measured" || site === "answered") return ["responseTime", ...rest]
  return [site === "loading" ? undefined : "ready", ...rest]
}

function ofQueue(facts: NumberFacts): Slot[] | undefined {
  if (facts.usage === "loading") return undefined
  if (facts.queue === "unmeasured") return ["ready", ...amountsOr(facts, "restarts")]
  return ["waiting", "ready", ...amountsOr(facts).slice(0, 1)]
}

/** The numbers, by the first that holds: a public domain, a queue, a schedule, a disk, none of
 * these. Undefined until that is known. */
export function numbersOf(facts: NumberFacts): Slot[] | undefined {
  if (facts.domain) return ofSite(facts)
  if (facts.queue === "loading") return undefined
  if (facts.queue !== "none") return ofQueue(facts)
  if (facts.of === "schedule") return ["lastRun", "duration", "nextRun"]
  if (facts.disk === "loading" || facts.usage === "loading") return undefined
  const inService = facts.of === "service"
  if (facts.disk === "known")
    return ["storage", ...amountsOr(facts, inService ? "ready" : undefined)]
  return inService ? ["restarts", ...amountsOr(facts, "ready")] : amountsOr(facts, "ready")
}

/** The numbers a page shows once it showed `before`: a number keeps its place while the page is
 * open, and only a place that was not known is filled. */
export function settled(before: Slot[] | undefined, now: Slot[] | undefined): Slot[] | undefined {
  if (!before || !now) return before ?? now
  return before.map((slot, i) => slot ?? now[i])
}

/** What a site's answer says of it: a 5xx is an error page, and any other status is an answer,
 * since many APIs have nothing at `/`. */
export const isErrorPage = (status: number) => status >= 500
