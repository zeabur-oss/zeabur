// Kubernetes events in plain words, and the rows they make when one service repeats one cause.
import type { Schemas } from "@/api/client"
import { newestFirst } from "@/model/service"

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
  /** The replicas they are about, the newest event's first. */
  pods: string[]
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

/** The container, for a pod's event about one: each can fail for its own reason. */
const partOf = ({ regarding }: ClusterEvent) => regarding?.fieldPath

function clusterKey(event: ClusterEvent): string {
  const about = event.service ?? event.regarding
  if (!about) return event.id
  return JSON.stringify([about.namespace, about.kind, about.name, partOf(event), causeOf(event)])
}

/** `events` of the cluster, newest first, as one row for each cause of each service or object. */
export const eventRows = (events: readonly ClusterEvent[]): EventRow[] => rowsBy(events, clusterKey)

/** The events of one service as one row for each cause, newest first. */
export const serviceEventRows = (events: readonly Event[]): EventRow[] =>
  rowsBy(events.toSorted(newestFirst), (event) =>
    JSON.stringify([event.regarding?.kind, partOf(event), causeOf(event)]),
  )

function rowsBy(
  events: readonly ClusterEvent[],
  keyOf: (event: ClusterEvent) => string,
): EventRow[] {
  const rows = new Map<string, EventRow>()
  for (const event of events) {
    const key = keyOf(event)
    const row = rows.get(key)
    if (row) addTo(row, event)
    else rows.set(key, rowOf(event))
  }
  return [...rows.values()]
}

const podOf = ({ regarding }: ClusterEvent) =>
  regarding?.kind === "Pod" ? regarding.name : undefined

function rowOf(event: ClusterEvent): EventRow {
  const pod = podOf(event)
  return {
    event,
    pods: pod ? [pod] : [],
    count: event.count,
    warning: event.type === "Warning",
  }
}

function addTo(row: EventRow, event: ClusterEvent) {
  const pod = podOf(event)
  if (pod && !row.pods.includes(pod)) row.pods.push(pod)
  row.count += event.count
  row.warning ||= event.type === "Warning"
  if (saysMore(event, row.event)) row.event = { ...row.event, note: event.note }
}

/** A pod has three events about its image. Two name only the state ("Error: ErrImagePull").
 * Another pod may be about an older image. */
const saysMore = (event: ClusterEvent, shown: ClusterEvent) =>
  event.warning === "imagePull" &&
  event.regarding?.name === shown.regarding?.name &&
  event.note.length > shown.note.length
