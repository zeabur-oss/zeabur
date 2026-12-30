import {
  archiveUrl,
  contentUrl,
  entryAt,
  findQuery,
  listQuery,
  previewQuery,
  reader,
  refreshFiles,
  type ContainerPlace,
} from "@/api/files"
import { socketUrl } from "@/api/socket"
import * as zeabur from "@/api/zeabur"
import type { FileSource } from "@/components/files/source"
import { writeFile } from "@/api/container-upload"
import type { Translate } from "@/i18n"
import { nameOf, parentOf, within } from "@/api/paths"
import { ContainerDocument } from "@/components/pod-files/container-document"
import {
  allowedAt,
  markOf,
  mountOf,
  packs,
  sourceOf,
  type Files,
  type Mount,
} from "@/components/pod-files/file-paths"

const isNamed = (kind: Mount["kind"]) =>
  kind === "claim" || kind === "configMap" || kind === "secret"

function noteOf(t: Translate, mount: Mount | undefined): string | undefined {
  if (!mount) return undefined
  const { kind, object, lost } = mount
  const note =
    object && isNamed(kind)
      ? t(`files.note.${kind}`, object)
      : t(`files.note.${kind === "image" ? "image" : lost ? "emptyDir" : "other"}`)
  // A ConfigMap's and a Secret's files are read-only in every pod, and edited through the object.
  const readOnly = mount.readOnly && sourceOf(mount) === undefined
  return readOnly ? t("files.about", [note, t("files.note.readOnly")]) : note
}

/** The files of a container, read and changed through `exec`. */
export function containerSource(
  t: Translate,
  place: ContainerPlace,
  files: Files,
  {
    why,
    database,
    openTerminal,
  }: {
    /** Why the person may not write. */
    why?: string
    /** Its disk holds a database's own files. */
    database: boolean
    openTerminal?: (folder: string) => void
  },
): FileSource {
  const { project, pod } = place
  const at = reader(place)
  const disks = files.mounts.filter((m) => m.kind === "claim")
  return {
    why,
    Document: ContainerDocument,
    openTerminal,
    largest: files.limits.transfer,
    list: (folder) => listQuery(place, folder),
    find: (folder, text) => findQuery(place, folder, text),
    read: (path) => previewQuery(place, path),
    locate: async (path) => {
      if (path === "/") return { folder: path }
      const entry = await entryAt(place, parentOf(path), nameOf(path))
      if (!entry?.opens) return undefined
      return entry.folder ? { folder: path } : { folder: parentOf(path), file: nameOf(path) }
    },
    allows: (entry) => (why ? new Set() : allowedAt(files, entry)),
    mark: (path) => {
      const mount = files.mounts.find((m) => m.path === path && m.kind !== "image")
      return mount && markOf(mount)
    },
    note: (path) => noteOf(t, mountOf(files.mounts, path)),
    risk: (paths) =>
      database && paths.some((path) => disks.some((d) => within(path, d.path)))
        ? t("files.databaseRisk")
        : undefined,
    download: ({ path, folder, opens }) => {
      if (!opens) return undefined
      if (folder) return packs(files, path) ? archiveUrl(place, path) : undefined
      return mountOf(files.mounts, path)?.kind === "secret" ? undefined : contentUrl(place, path)
    },
    address: (path) => path,
    write: (path, file, { replace, onProgress }) =>
      writeFile(
        socketUrl(
          window.location,
          zeabur.getUploadFileUrl(project, pod, { ...at, path, size: file.size, replace }),
        ),
        file,
        onProgress,
      ),
    makeFolder: (path) => zeabur.makeFolder(project, pod, { ...at, path }),
    move: (path, to, replace) => zeabur.moveFile(project, pod, { ...at, path, to, replace }),
    copy: (path, to, replace) => zeabur.copyFile(project, pod, { ...at, path, to, replace }),
    remove: ({ path }) => zeabur.deleteFile(project, pod, { ...at, path }),
    refresh: () => refreshFiles(project, pod),
  }
}
