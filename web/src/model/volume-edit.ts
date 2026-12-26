// The Storage section's editor: a service's volumes as rows to grow, move, protect, add and
// remove, and the changes that carry them into one plan.
import { claimOf } from "@/model/service"
import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { parseQuantity } from "@/lib/amount"
import { fits } from "@/model/rules"
import { defaultClaimName, volumeRequest } from "@/routes/service/volume"

type Change = Schemas.Change

export interface VolumeRow {
  id: string
  /** The container that mounts it, when the workload has several. */
  container?: string
  mountPath: string
  size: string
  readOnly: boolean
  /** As in the cluster; absent for an added row. */
  was?: { mountPath: string; size: string; readOnly: boolean; claim: string }
  removed: boolean
  /** An added row's volume name; `null` while it follows the mount path. */
  name: string | null
  /** An added row's claim name; `null` while it follows the volume name. */
  claimName: string | null
  accessMode: Schemas.AccessMode
  /** An added row's StorageClass; absent for the cluster's default. */
  storageClass?: string
}

export type RowState = "same" | "changed" | "added" | "removed"

export type VolumeProblem =
  | "badPath"
  | "pathTaken"
  | "badSize"
  | "shrinks"
  | "badName"
  | "nameTaken"
  | "badClaimName"
  | "noClass"

export function rowState(row: VolumeRow): RowState {
  if (!row.was) return "added"
  if (row.removed) return "removed"
  return row.mountPath.trim() === row.was.mountPath &&
    row.size.trim() === row.was.size &&
    row.readOnly === row.was.readOnly
    ? "same"
    : "changed"
}

const blank = (row: VolumeRow) => !row.was && row.mountPath.trim() === "" && row.name === null

const live = (row: VolumeRow) => !row.removed && !blank(row)

const VOLUME_NAME = rules["VolumeRequest.name"]
const CLAIM_NAME = rules["VolumeRequest.claimName"]

/** The volume name an added row gets from its mount path: `/var/lib/data` is `data`. */
export function nameFromPath(mountPath: string): string {
  const last = mountPath.trim().split("/").filter(Boolean).at(-1) ?? ""
  const name = last
    .toLowerCase()
    .replace(/[^a-z0-9-]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, VOLUME_NAME.maxLength)
    .replace(/-+$/, "")
  return name || "data"
}

/** The name of `mountPath` that no volume in `taken` has: `data`, then `data-2`. */
export function freeName(mountPath: string, taken: ReadonlySet<string>): string {
  const name = nameFromPath(mountPath)
  let free = name
  for (let n = 2; taken.has(free); n++) {
    const end = `-${n}`
    free = `${name.slice(0, VOLUME_NAME.maxLength - end.length)}${end}`
  }
  return free
}

export const nameOf = (row: VolumeRow) => row.name ?? nameFromPath(row.mountPath)

export const claimNameOf = (workload: string, row: VolumeRow) =>
  row.claimName ?? defaultClaimName(workload, nameOf(row))

/** A mount beside the rows. */
interface Taken {
  container?: string
  mountPath: string
  name?: string | null
}

/** A path is a container's own; a volume name is the whole pod's. */
const placeOf = (mount: Taken) => rowId(mount.container ?? "", mount.mountPath.trim())

/** What is wrong with each row; `taken` holds the other mounts of the service. */
export function problemsOf(
  rows: readonly VolumeRow[],
  taken: readonly Taken[] = [],
): Map<string, VolumeProblem> {
  const mounted = rows.filter(live)
  const paths = [...new Set(taken.map(placeOf)), ...mounted.map(placeOf)]
  const names = [
    ...new Set(taken.flatMap(({ name }) => name ?? [])),
    ...mounted.filter((row) => !row.was).map(nameOf),
  ]
  const repeats = (all: string[], one: string) => all.indexOf(one) !== all.lastIndexOf(one)
  const problems = new Map<string, VolumeProblem>()
  for (const row of mounted) {
    const path = row.mountPath.trim()
    const problem = !path.startsWith("/")
      ? "badPath"
      : repeats(paths, placeOf(row))
        ? "pathTaken"
        : (sizeProblem(row) ??
          (row.was ? undefined : nameProblem(row, repeats(names, nameOf(row)))))
    if (problem) problems.set(row.id, problem)
  }
  return problems
}

function sizeProblem({ size, was }: VolumeRow): VolumeProblem | undefined {
  // A claim that reports no size keeps its blank.
  if (size.trim() === was?.size) return undefined
  const bytes = parseQuantity(size)
  if (bytes === undefined || bytes <= 0) return "badSize"
  return was && bytes < (parseQuantity(was.size) ?? 0) ? "shrinks" : undefined
}

function nameProblem(row: VolumeRow, shared: boolean): VolumeProblem | undefined {
  if (!fits(nameOf(row), VOLUME_NAME)) return "badName"
  if (shared) return "nameTaken"
  return row.claimName !== null && !fits(row.claimName.trim(), CLAIM_NAME)
    ? "badClaimName"
    : undefined
}

/** The change of where a volume is mounted, or how. */
function mountEdits(
  row: VolumeRow,
  was: NonNullable<VolumeRow["was"]>,
  workload: Schemas.WorkloadRef,
): Change[] {
  const mountPath = row.mountPath.trim()
  const moved = mountPath !== was.mountPath
  const switched = row.readOnly !== was.readOnly
  if (!moved && !switched) return []
  return [
    {
      op: "editMount",
      workload,
      container: row.container,
      mountPath: was.mountPath,
      newMountPath: moved ? mountPath : undefined,
      readOnly: switched ? row.readOnly : undefined,
    },
  ]
}

/** Removals first, so an added or moved volume may take a freed path; then mounts, sizes and
 * new volumes. `grown` names the claims a new size is for, when each replica has its own. */
export function changesOf(
  rows: readonly VolumeRow[],
  workload: Schemas.WorkloadRef,
  grown: (claim: string, size: string) => string[] = (claim) => [claim],
): Change[] {
  const removes: Change[] = []
  const mounts: Change[] = []
  const sizes: Change[] = []
  const adds: Change[] = []
  for (const row of rows) {
    const state = rowState(row)
    const { was } = row
    if (state === "removed" && was)
      removes.push({
        op: "removeVolume",
        workload,
        container: row.container,
        mountPath: was.mountPath,
      })
    else if (state === "changed" && was) {
      mounts.push(...mountEdits(row, was, workload))
      const size = row.size.trim()
      if (size !== was.size)
        sizes.push(
          ...grown(was.claim, size).map((claim) => ({ op: "expandVolume" as const, claim, size })),
        )
    } else if (state === "added" && !blank(row))
      adds.push({
        op: "addVolume",
        workload,
        container: row.container,
        volume: volumeRequest(workload.name, {
          name: nameOf(row),
          mountPath: row.mountPath,
          size: row.size,
          claimName: row.claimName,
          accessMode: row.accessMode,
          storageClass: row.storageClass,
        }),
      })
  }
  return [...removes, ...mounts, ...sizes, ...adds]
}

export const rowId = (container: string, mountPath: string) => `${container}/${mountPath}`

/** A disk as the cluster has it, to edit. */
export const rowOf = (container: string, mount: Schemas.Mount, multi: boolean): VolumeRow => {
  const was = {
    mountPath: mount.mountPath,
    size: mount.size ?? "",
    readOnly: mount.readOnly ?? false,
    claim: claimOf(mount),
  }
  return {
    ...was,
    id: rowId(container, mount.mountPath),
    container: multi ? container : undefined,
    was,
    removed: false,
    name: null,
    claimName: null,
    accessMode: "ReadWriteOnce",
  }
}
