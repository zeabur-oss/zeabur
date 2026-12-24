import { useQuery } from "@tanstack/react-query"
import WarningFillIcon from "~icons/ph/warning-fill"

import * as zeabur from "@/api/zeabur"
import { listQuery, previewQuery, refreshFiles, type Place } from "@/api/files"
import {
  Confirm,
  NameDialog,
  Preview,
  putBytes,
  UploadDialog,
  useSize,
  useWrite,
  type Upload,
} from "@/components/file-manager"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { useT } from "@/i18n"
import {
  type Files,
  type Mount,
  type Entry,
  reader,
  contentUrl,
  join,
  parentOf,
  nameOf,
  mountOf,
} from "@/routes/service/file-paths"

export function FilePreview({
  place,
  path,
  onClose,
}: {
  place: Place
  path: string
  onClose: () => void
}) {
  const preview = useQuery(previewQuery(place, path))
  return (
    <Preview
      name={nameOf(path)}
      path={path}
      href={contentUrl(place, path)}
      preview={preview}
      onClose={onClose}
    />
  )
}

/** Runs a write once, then reads the pod's files again. */
const usePodWrite = (place: Place, onDone: () => void) =>
  useWrite(() => refreshFiles(place.project, place.pod), onDone)

function LostWarning({ mount }: { mount?: Mount }) {
  const t = useT()
  if (!mount?.lost) return null
  return (
    <Alert variant="warn" role="note">
      <WarningFillIcon aria-hidden="true" />
      <AlertDescription>
        {mount.kind === "image" ? t("files.imageNotice") : t("files.emptyDirNotice")}
      </AlertDescription>
    </Alert>
  )
}

export function FolderDialog({
  place,
  files,
  folder,
  onClose,
}: {
  place: Place
  files: Files
  folder: string
  onClose: () => void
}) {
  const t = useT()
  return (
    <NameDialog
      title={t("files.newFolder")}
      action={t("files.create")}
      label={t("files.folderName")}
      folder={folder}
      refresh={() => refreshFiles(place.project, place.pod)}
      onSave={(name) =>
        zeabur.makeFolder(place.project, place.pod, {
          container: place.container,
          via: place.via,
          path: join(folder, name),
        })
      }
      onClose={onClose}
    >
      <LostWarning mount={mountOf(files.mounts, folder)} />
    </NameDialog>
  )
}

export function RenameDialog({
  place,
  path,
  onClose,
}: {
  place: Place
  path: string
  onClose: () => void
}) {
  const t = useT()
  const old = nameOf(path)
  return (
    <NameDialog
      title={t("files.renameTitle", old)}
      action={t("files.rename")}
      label={t("files.newName")}
      initial={old}
      folder={parentOf(path)}
      refresh={() => refreshFiles(place.project, place.pod)}
      onSave={(name) =>
        zeabur.moveFile(place.project, place.pod, {
          container: place.container,
          via: place.via,
          path,
          to: join(parentOf(path), name),
        })
      }
      onClose={onClose}
    />
  )
}

export function DeleteDialog({
  place,
  files,
  entry,
  path,
  onClose,
}: {
  place: Place
  files: Files
  entry: Entry
  path: string
  onClose: () => void
}) {
  const t = useT()
  const size = useSize()
  const mount = mountOf(files.mounts, path)
  const { busy, problem, run } = usePodWrite(place, onClose)
  const directory = entry.type === "directory"
  const what = directory
    ? t("files.deleteFolder", entry.name)
    : t("files.deleteFile", entry.name, entry.size ? size(entry.size) : "")
  return (
    <Confirm
      title={t("files.deleteTitle", entry.name)}
      action={t("files.deleteConfirm", entry.name)}
      destructive
      busy={busy}
      problem={problem}
      onClose={onClose}
      onConfirm={() =>
        void run(
          async () =>
            await zeabur.deleteFile(place.project, place.pod, {
              container: place.container,
              via: place.via,
              path,
            }),
        )
      }
    >
      <Alert variant="warn" role="note">
        <WarningFillIcon aria-hidden="true" />
        <AlertDescription>
          {what}{" "}
          {mount?.kind === "claim" && mount.object
            ? t("files.deleteClaim", mount.object)
            : t("files.deleteForever")}
        </AlertDescription>
      </Alert>
      <dl className="grid grid-cols-pairs gap-x-4 gap-y-1">
        <dt className="text-muted-foreground">{t("files.target")}</dt>
        <dd className="font-mono break-all" translate="no">
          {path}
        </dd>
        <dt className="text-muted-foreground">{t("files.replicaLabel")}</dt>
        <dd className="font-mono break-all" translate="no">
          {place.pod}
        </dd>
      </dl>
    </Confirm>
  )
}

/** One file, as raw bytes. */
const send = (
  place: Place,
  path: string,
  file: File,
  replace: boolean,
  onProgress: (done: number) => void,
) =>
  putBytes(
    zeabur.getUploadFileUrl(place.project, place.pod, {
      ...reader(place),
      path,
      ...(replace ? { replace } : {}),
    }),
    file,
    onProgress,
  )

export function PodUploadDialog({
  place,
  files,
  folder,
  chosen,
  onClose,
  onProgress,
}: {
  place: Place
  files: Files
  folder: string
  chosen: File[]
  onClose: () => void
  onProgress: (uploads: Upload[]) => void
}) {
  const t = useT()
  const size = useSize()
  const listed = useQuery(listQuery(place, folder, "")).data?.items ?? []
  const existing = new Set(listed.map((e) => e.name))
  const tooLarge = chosen.some((f) => f.size > files.limits.transfer)
  return (
    <UploadDialog
      chosen={chosen}
      existing={existing}
      where={
        <p>
          {t("files.uploadTo")}{" "}
          <span className="font-mono" translate="no">
            {folder}
          </span>
        </p>
      }
      blocked={tooLarge}
      send={(file, progress) =>
        send(place, join(folder, file.name), file, existing.has(file.name), progress)
      }
      refresh={() => refreshFiles(place.project, place.pod)}
      onClose={onClose}
      onProgress={onProgress}
    >
      {tooLarge ? (
        <Alert variant="destructive" role="note">
          <WarningFillIcon aria-hidden="true" />
          <AlertDescription>
            {t("files.uploadTooLarge", size(files.limits.transfer))}
          </AlertDescription>
        </Alert>
      ) : (
        <p className="type-meta text-muted-foreground">
          {t("files.uploadLimit", size(files.limits.transfer))}
        </p>
      )}
      <LostWarning mount={mountOf(files.mounts, folder)} />
    </UploadDialog>
  )
}
