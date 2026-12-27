import type { Schemas } from "@/api/client"
import type { FileAction, Mark } from "@/components/files/source"
import { within } from "@/api/paths"

export type Files = Schemas.Files
export type Mount = Schemas.FileMount

/** The mount a path is in: the deepest that holds it. */
export function mountOf(mounts: Mount[], path: string): Mount | undefined {
  return mounts
    .filter((m) => within(path, m.path))
    .reduce<Mount | undefined>((a, m) => (!a || m.path.length > a.path.length ? m : a), undefined)
}

export const canKeep = (mount: Mount | undefined) =>
  mount?.kind === "image" || mount?.kind === "emptyDir"

/** Where the files open: a database at its disk, anything else where its program starts. */
export function startFolder(files: Files, database: boolean): string {
  const folders = files.mounts.filter((m) => !m.file && m.kind !== "image")
  // A debug container has its own files where the image's are, so only the volumes are read.
  if (files.reader.kind === "debugContainer") return folders.find(shared)?.path ?? "/"
  const disk = folders.find((m) => m.kind === "claim")
  return database && disk ? disk.path : (files.workingDir ?? "/")
}

/** A debug container shares only whole volumes with the application. */
const shared = (mount: Mount | undefined) =>
  mount !== undefined && mount.kind !== "image" && mount.subPath == null

export const outOfReach = (files: Files, path: string) =>
  files.reader.kind === "debugContainer" && !shared(mountOf(files.mounts, path))

/** The ConfigMap or Secret behind a mount, for its editor. */
export interface Source {
  kind: "ConfigMap" | "Secret"
  name: string
}

export function sourceOf(mount: Mount | undefined): Source | undefined {
  if (!mount?.object) return undefined
  if (mount.kind === "configMap") return { kind: "ConfigMap", name: mount.object }
  if (mount.kind === "secret") return { kind: "Secret", name: mount.object }
  return undefined
}

/** The key of the ConfigMap or Secret behind `mount` that a file is made of, when known. */
export function keyOf(mount: Mount, path: string): string | undefined {
  const inMount = path.slice(mount.path.length + 1)
  const inVolume = [mount.subPath, inMount].filter(Boolean).join("/")
  return mount.items ? new Map(Object.entries(mount.items)).get(inVolume) : inVolume
}

const marks: Record<Schemas.FileMountKind, Mark | undefined> = {
  claim: "disk",
  configMap: "config",
  secret: "secret",
  emptyDir: "temp",
  image: undefined,
  other: "volume",
}
export const markOf = (mount: Mount) => marks[mount.kind]

/** A mount point, or a folder that holds one, stays where the pod mounts it. */
const holdsMount = (mounts: Mount[], path: string) =>
  path === "/" || mounts.some((m) => m.path !== "/" && within(m.path, path))

/** What the server lets the person do at a path. */
export function allowedAt(
  files: Files,
  { path, folder }: { path: string; folder: boolean },
): ReadonlySet<FileAction> {
  if (outOfReach(files, path)) return new Set()
  const { mounts } = files
  const mount = mountOf(mounts, path)
  const takes = mount === undefined || !mount.readOnly
  const whole = !holdsMount(mounts, path)
  const secret = mount?.kind === "secret"
  const allowed: [FileAction, boolean][] = [
    ["add", folder && takes],
    ["move", whole && takes],
    ["delete", whole && takes],
    ["copy", whole && !secret],
    ["preview", !folder && !secret],
    // A save replaces the file, and a file that is itself a mount cannot be replaced.
    ["edit", !folder && takes && !mount?.file],
  ]
  return new Set(allowed.flatMap(([action, may]) => (may ? [action] : [])))
}

/** Whether a folder downloads as an archive: not a Secret's, nor one with a mount below it. */
export const packs = (files: Files, path: string) =>
  path !== "/" &&
  !outOfReach(files, path) &&
  mountOf(files.mounts, path)?.kind !== "secret" &&
  !files.mounts.some((m) => m.path !== path && within(m.path, path))
