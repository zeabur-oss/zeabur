// Kubernetes events in plain words, and the rows they make when one service repeats one cause.
import type { Schemas } from "@/api/client"

type Event = Schemas.EventView

const words = {
  BackOff: "restarting",
  Unhealthy: "checkFailed",
  Killing: "stopping",
  Failed: "failed",
  FailedScheduling: "noServer",
  FailedMount: "mountFailed",
  FailedAttachVolume: "mountFailed",
  FailedMapVolume: "mountFailed",
  FailedCreate: "createFailed",
  FailedCreatePodSandBox: "startFailed",
  BackoffLimitExceeded: "gaveUp",
  DeadlineExceeded: "tookTooLong",
  Evicted: "evicted",
  TaintManagerEviction: "evicted",
  OOMKilling: "outOfMemory",
  SystemOOM: "outOfMemory",
  NodeHasInsufficientMemory: "lowMemory",
  NodeHasDiskPressure: "lowDisk",
  FreeDiskSpaceFailed: "lowDisk",
  NodeNotReady: "notReady",
  NodeReady: "ready",
  NodeNotSchedulable: "closed",
  NodeSchedulable: "open",
  Rebooted: "rebooted",
  ProvisioningFailed: "notCreated",
  ProvisioningSucceeded: "created",
  WaitForFirstConsumer: "waitsForReplica",
  Scheduled: "placed",
  Pulling: "pulling",
  Pulled: "pulled",
  Created: "containerCreated",
  Started: "containerStarted",
  ScalingReplicaSet: "scaling",
  SuccessfulCreate: "replicaCreated",
  SuccessfulDelete: "replicaRemoved",
  SawCompletedJob: "runEnded",
  Completed: "completed",
} as const

/** A scheduled job makes runs; every other object with these reasons makes replicas. */
const scheduledJobWords = {
  SuccessfulCreate: "runStarted",
  SuccessfulDelete: "runRemoved",
} as const

export type EventWord =
  | (typeof words)[keyof typeof words]
  | (typeof scheduledJobWords)[keyof typeof scheduledJobWords]
  | "imagePull"

const lookUp = <Word>(table: Record<string, Word>, reason: string): Word | undefined =>
  Object.hasOwn(table, reason) ? table[reason] : undefined

/** What an event says in plain words; `undefined` for a reason without any. */
export function eventWord({
  reason,
  warning,
  regarding,
}: Pick<Event, "reason" | "warning" | "regarding">): EventWord | undefined {
  if (warning === "imagePull") return "imagePull"
  const run = regarding?.kind === "CronJob" ? lookUp(scheduledJobWords, reason) : undefined
  return run ?? lookUp<EventWord>(words, reason)
}

type ClusterEvent = Schemas.ClusterEventView

/** Events of one service, or of one object, with one cause. */
export interface EventRow {
  /** The newest of them, with the message that says the most. */
  event: ClusterEvent
  /** How many times all of them happened. */
  count: number
  warning: boolean
}

/** The kubelet gives `Failed` to every container that cannot start, so its note is part of the
 * cause. */
function causeOf({ warning, reason, note }: ClusterEvent): string {
  if (warning === "imagePull") return "imagePull"
  return reason === "Failed" ? `Failed ${note}` : reason
}

function rowKey(event: ClusterEvent): string {
  const about = event.service ?? event.regarding
  if (!about) return event.id
  // The container, for a pod's event about one: each can fail for its own reason.
  const part = event.regarding?.fieldPath
  return JSON.stringify([about.namespace, about.kind, about.name, part, causeOf(event)])
}

/** `events`, newest first, as one row for each cause. */
export function eventRows(events: ClusterEvent[]): EventRow[] {
  const rows = new Map<string, EventRow>()
  for (const event of events) {
    const key = rowKey(event)
    const row = rows.get(key)
    if (!row) {
      rows.set(key, { event, count: event.count, warning: event.type === "Warning" })
      continue
    }
    row.count += event.count
    row.warning ||= event.type === "Warning"
    // A pod has three events about its image. Two name only the state ("Error: ErrImagePull").
    // Another pod may be about an older image.
    if (
      event.warning === "imagePull" &&
      event.regarding?.name === row.event.regarding?.name &&
      event.note.length > row.event.note.length
    )
      row.event = { ...row.event, note: event.note }
  }
  return [...rows.values()]
}
