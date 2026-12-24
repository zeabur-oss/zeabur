import type { ReactNode } from "react"
import DotsThreeIcon from "~icons/ph/dots-three"
import DownloadSimpleIcon from "~icons/ph/download-simple"
import FileIcon from "~icons/ph/file"
import FolderIcon from "~icons/ph/folder"
import LinkSimpleIcon from "~icons/ph/link-simple"
import PencilSimpleIcon from "~icons/ph/pencil-simple"
import TrashIcon from "~icons/ph/trash"

import type { Place } from "@/api/files"
import { Ago } from "@/components/bits"
import { useSize } from "@/components/file-manager"
import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import {
  contentUrl,
  join,
  mountOf,
  within,
  type Entry,
  type Files,
  type Mount,
  type Source,
} from "@/routes/service/file-paths"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"

export type Dialogs =
  | { kind: "rename"; entry: Entry; path: string }
  | { kind: "delete"; entry: Entry; path: string }
  | { kind: "folder" }
  | { kind: "upload"; files: File[] }
  | { kind: "editor"; source: Source }

/** A mount point, or a folder that holds one, stays where the pod mounts it. */
const holdsMount = (mounts: Mount[], path: string) =>
  path === "/" || mounts.some((m) => m.path !== "/" && within(m.path, path))

const isoOf = (seconds: number) => new Date(seconds * 1000).toISOString()

/** What a mounted folder or file is, and the object it comes from. */
function MountLabel({ mount }: { mount: Mount }) {
  const t = useT()
  const object = [mount.object, mount.file ? undefined : mount.subPath].filter(Boolean).join("/")
  return (
    <>
      <Badge variant="secondary">{t(`files.kind.${mount.kind}`)}</Badge>
      {object ? (
        <span className="hidden min-w-0 truncate type-mono text-secondary @lg:block" translate="no">
          {object}
        </span>
      ) : null}
    </>
  )
}

function NameCell({ onOpen, children }: { onOpen?: () => void; children: ReactNode }) {
  const className = "flex min-h-10 w-full min-w-0 items-center gap-3 pl-4 text-left"
  return (
    <td className="w-full max-w-0 p-0">
      {onOpen ? (
        <button type="button" onClick={onOpen} className={cn(className, "text-main")}>
          {children}
        </button>
      ) : (
        <span className={cn(className, "text-secondary")}>{children}</span>
      )}
    </td>
  )
}

const row = "group transition-colors hover:bg-v2-surface-hover"

/** Mounts by their path, where their folder cannot be listed. */
export function MountTable({
  mounts,
  onOpen,
}: {
  mounts: Mount[]
  /** What opens the mount; nothing when it cannot be opened now. */
  onOpen: (mount: Mount) => (() => void) | undefined
}) {
  const t = useT()
  return (
    <table className="my-1 w-full text-sm" aria-label={t("files.mounts")}>
      <tbody>
        {mounts.map((mount) => {
          const Icon = mount.file || mount.subPath ? FileIcon : FolderIcon
          return (
            <tr key={mount.path} className={row}>
              <NameCell onOpen={onOpen(mount)}>
                <Icon aria-hidden="true" className="size-4 shrink-0 text-secondary" />
                <span className="truncate type-mono" translate="no">
                  {mount.path}
                </span>
                <MountLabel mount={mount} />
              </NameCell>
            </tr>
          )
        })}
      </tbody>
    </table>
  )
}

function EntryIcon({ entry }: { entry: Entry }) {
  const Icon = entry.type === "directory" ? FolderIcon : entry.link ? LinkSimpleIcon : FileIcon
  return <Icon aria-hidden="true" className="size-4 shrink-0 text-secondary" />
}

export function EntryTable({
  place,
  files,
  path,
  entries,
  empty,
  onFolder,
  onFile,
  onDialog,
}: {
  place: Place
  files: Files
  path: string
  entries: Entry[]
  /** What shows when there are none. */
  empty: ReactNode
  onFolder: (path: string) => void
  onFile: (name: string) => void
  onDialog: (dialog: Dialogs) => void
}) {
  const t = useT()
  const size = useSize()
  if (entries.length === 0) return empty
  return (
    <table className="my-1 w-full text-sm" aria-label={path}>
      <thead className="sr-only">
        <tr>
          <th>{t("files.name")}</th>
          <th>{t("files.modified")}</th>
          <th>{t("files.size")}</th>
          <th>{t("files.actions")}</th>
        </tr>
      </thead>
      <tbody>
        {entries.map((entry) => {
          const full = join(path, entry.name)
          const mount = files.mounts.find((m) => m.path === full)
          const open =
            entry.type === "directory"
              ? () => onFolder(full)
              : entry.type === "file"
                ? () => onFile(entry.name)
                : undefined
          return (
            <tr key={entry.name} className={row}>
              <NameCell onOpen={open}>
                <EntryIcon entry={entry} />
                <span className="truncate" translate="no">
                  {entry.name}
                </span>
                {mount ? <MountLabel mount={mount} /> : null}
              </NameCell>
              <td className="hidden px-3 text-right text-xs whitespace-nowrap text-secondary @lg:table-cell">
                <Ago iso={isoOf(entry.modified)} />
              </td>
              <td className="px-3 text-right text-xs whitespace-nowrap text-secondary tabular-nums">
                {entry.type === "directory" || entry.size == null ? null : size(entry.size)}
              </td>
              <td className="w-10 pr-2 text-right group-hover:opacity-100 focus-within:opacity-100 has-aria-expanded:opacity-100 pointer-fine:opacity-0">
                <RowMenu
                  place={place}
                  files={files}
                  entry={entry}
                  path={full}
                  onDialog={onDialog}
                />
              </td>
            </tr>
          )
        })}
      </tbody>
    </table>
  )
}

function RowMenu({
  place,
  files,
  entry,
  path,
  onDialog,
}: {
  place: Place
  files: Files
  entry: Entry
  path: string
  onDialog: (dialog: Dialogs) => void
}) {
  const t = useT()
  const mount = mountOf(files.mounts, path)
  const download = entry.type === "file" && mount?.kind !== "secret"
  const fixed = !mount || mount.readOnly || holdsMount(files.mounts, path)
  if (!download && fixed) return null
  return (
    <Menu>
      <MenuTrigger
        render={
          <Button variant="muted" size="icon-xs" aria-label={t("files.actionsFor", entry.name)} />
        }
      >
        <DotsThreeIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent align="end">
        {download ? (
          <MenuItem render={<a href={contentUrl(place, path)} download={entry.name} />}>
            <DownloadSimpleIcon aria-hidden="true" />
            {t("files.download")}
          </MenuItem>
        ) : null}
        {fixed ? null : (
          <>
            <MenuItem onClick={() => onDialog({ kind: "rename", entry, path })}>
              <PencilSimpleIcon aria-hidden="true" />
              {t("files.rename")}
            </MenuItem>
            <MenuItem onClick={() => onDialog({ kind: "delete", entry, path })}>
              <TrashIcon aria-hidden="true" />
              {t("files.delete")}
            </MenuItem>
          </>
        )}
      </MenuContent>
    </Menu>
  )
}
