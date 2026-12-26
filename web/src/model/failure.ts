// What is known of a failure whose cause is not, as the server found it.
import type { Schemas } from "@/api/client"

const minutesFrom = (change: string, failure: string) =>
  Math.floor((Date.parse(failure) - Date.parse(change)) / 60_000)

/** The change the failure came right after, and the whole minutes between them. The cluster keeps
 * only the last stop of a container, so after more stops the minutes are not known. */
export function changeBefore(
  { justBefore, changes, since }: Schemas.ServiceFailure,
  restarts: number,
) {
  const [newest] = changes
  if (justBefore !== "changed" || !newest || !since) return undefined
  // A deployment also counts as an edit of the settings; the image says more.
  const change = changes.find((c) => c.images?.length && minutesFrom(c.at, newest.at) < 1) ?? newest
  return { change, minutes: restarts > 1 ? undefined : minutesFrom(change.at, since) }
}

const topics = ["logs", "config", "memory", "node"] as const

/** What a check looked at, from its sentence: `failure.check.<topic>.<found>`. */
export function topicOf({ message }: Schemas.Check): (typeof topics)[number] {
  const topic = message.key.split(".")[2]
  return topics.find((t) => t === topic) ?? "logs"
}

/** Whether the app stopped without a word, so its log does not hold the error. */
export const saidNothing = ({ checks }: Schemas.ServiceFailure) =>
  checks.some((check) => check.message.key === "failure.check.logs.empty")
