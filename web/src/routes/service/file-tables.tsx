import type { ReactNode } from "react"
import ClockCountdownIcon from "~icons/ph/clock-countdown"
import CubeIcon from "~icons/ph/cube"
import DotsThreeIcon from "~icons/ph/dots-three"
import DownloadSimpleIcon from "~icons/ph/download-simple"
import EyeIcon from "~icons/ph/eye"
import FileIcon from "~icons/ph/file"
import FolderIcon from "~icons/ph/folder"
import GearIcon from "~icons/ph/gear"
import HardDrivesIcon from "~icons/ph/hard-drives"
import LinkSimpleIcon from "~icons/ph/link-simple"
import LockSimpleIcon from "~icons/ph/lock-simple"
import PencilSimpleIcon from "~icons/ph/pencil-simple"
import TrashIcon from "~icons/ph/trash"

import type { Schemas } from "@/api/client"
import type { Place } from "@/api/files"
import { Ago } from "@/components/bits"
import {
  cell,
  Crumbs,
  EntryTableHead,
  FileTableHead,
  opener,
  row,
  useSize,
  type Crumb,
} from "@/components/file-manager"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useT, type Translate } from "@/i18n"
import { cn } from "@/lib/utils"
import {
  type Files,
  type Mount,
  type Entry,
  contentUrl,
  join,
  within,
  mountOf,
} from "@/routes/service/file-paths"

type Kind = Schemas.FileMountKind

/** A mount point, or a folder that holds one, stays where the pod mounts it. */
const holdsMount = (mounts: Mount[], path: string) =>
  path === "/" || mounts.some((m) => m.path !== "/" && within(m.path, path))

const isoOf = (seconds: number) => new Date(seconds * 1000).toISOString()

const kindIcon: Record<Kind, typeof HardDrivesIcon> = {
  claim: HardDrivesIcon,
  configMap: GearIcon,
  secret: LockSimpleIcon,
  emptyDir: ClockCountdownIcon,
  image: CubeIcon,
  other: FolderIcon,
}

/** What a mount keeps: read-only, lost when replaced or on restart, or nothing to say. */
function keeps(t: Translate, mount: Mount): string | undefined {
  if (mount.readOnly) return t("files.readOnly")
  if (mount.lost === "replaced") return t("files.lostOnReplace")
  if (mount.lost === "restart") return t("files.lostOnRestart")
  return undefined
}

/** The first level: the volumes, then the image's own files. */
export function MountTable({ files, onOpen }: { files: Files; onOpen?: (path: string) => void }) {
  const t = useT()
  const viaDebug = files.reader.kind === "debugContainer"
  return (
    <table className="w-full text-sm max-sm:block" aria-label={t("files.volumes")}>
      <FileTableHead />
      <tbody className="divide-y max-sm:block">
        {files.mounts.map((mount) => {
          const Icon = kindIcon[mount.kind]
          const unreachable = viaDebug && mount.kind === "image"
          const open = onOpen && !unreachable ? () => onOpen(mount.path) : undefined
          const label = (
            <>
              <Icon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
              <span className="truncate font-mono" translate="no">
                {mount.path}
              </span>
            </>
          )
          return (
            <tr key={mount.path} className={row}>
              <td className={`${cell} max-w-0 sm:pl-4 max-sm:w-full max-sm:max-w-none`}>
                {open ? (
                  <button type="button" onClick={open} className={opener}>
                    {label}
                  </button>
                ) : (
                  <span className="flex min-w-0 items-center gap-2 text-muted-foreground">
                    {label}
                  </span>
                )}
              </td>
              <td className={`${cell} text-muted-foreground sm:whitespace-nowrap`}>
                <Tooltip content={t(`files.kindHint.${mount.kind}`)}>
                  <span className="cursor-help">{t(`files.kind.${mount.kind}`)}</span>
                </Tooltip>
                {mount.object || mount.subPath ? (
                  <span className="font-mono" translate="no">
                    {" "}
                    {[mount.object, mount.subPath].filter(Boolean).join("/")}
                  </span>
                ) : null}
              </td>
              <td
                className={`${cell} sm:pr-4 text-right text-muted-foreground sm:whitespace-nowrap max-sm:text-left`}
              >
                {unreachable
                  ? t("files.imageUnreachable")
                  : files.reader.kind === "none"
                    ? t("files.notListed")
                    : keeps(t, mount)}
              </td>
            </tr>
          )
        })}
      </tbody>
    </table>
  )
}

/** The path as a breadcrumb, starting at the volumes; above a mount is not its business. */
export function FolderHeader({
  mounts,
  path,
  onOpen,
  actions,
}: {
  mounts: Mount[]
  path?: string
  onOpen: (path: string | undefined) => void
  actions?: ReactNode
}) {
  const t = useT()
  const crumbs: Crumb<string | undefined>[] = [
    { at: undefined, label: t("files.volumes"), plain: true },
  ]
  const mount = path === undefined ? undefined : mountOf(mounts, path)
  if (path !== undefined && mount) {
    crumbs.push({ at: mount.path, label: mount.path })
    let at = mount.path
    for (const part of path.slice(mount.path.length).split("/").filter(Boolean)) {
      at = join(at, part)
      crumbs.push({ at, label: part })
    }
  }
  return <Crumbs crumbs={crumbs} onOpen={onOpen} actions={actions} />
}

export type Dialogs =
  | { kind: "preview"; path: string }
  | { kind: "rename"; entry: Entry; path: string }
  | { kind: "delete"; entry: Entry; path: string }
  | { kind: "folder" }
  | { kind: "upload"; files: File[] }
  | { kind: "editor"; editor: "ConfigMap" | "Secret"; name: string }

function EntryIcon({ entry }: { entry: Entry }) {
  const Icon = entry.type === "directory" ? FolderIcon : entry.link ? LinkSimpleIcon : FileIcon
  return (
    <Icon
      aria-hidden="true"
      className={cn(
        "size-4 shrink-0",
        entry.type === "directory" ? "text-foreground" : "text-muted-foreground",
      )}
    />
  )
}

export function EntryTable({
  place,
  files,
  mount,
  path,
  entries,
  onOpen,
  onDialog,
}: {
  place: Place
  files: Files
  mount?: Mount
  path: string
  entries: Entry[]
  onOpen: (path: string) => void
  onDialog: (dialog: Dialogs) => void
}) {
  const t = useT()
  const size = useSize()
  const secret = mount?.kind === "secret"
  if (entries.length === 0)
    return <p className="px-4 py-6 text-sm text-muted-foreground">{t("files.empty")}</p>
  return (
    <table className="w-full text-sm max-sm:block sm:table-fixed" aria-label={path}>
      <EntryTableHead />
      <tbody className="divide-y max-sm:block">
        {entries.map((entry) => {
          const full = join(path, entry.name)
          const directory = entry.type === "directory"
          const file = entry.type === "file"
          const label = (
            <>
              <EntryIcon entry={entry} />
              <span className="truncate font-mono" translate="no">
                {entry.name}
              </span>
            </>
          )
          const open = directory
            ? () => onOpen(full)
            : file && !secret
              ? () => onDialog({ kind: "preview", path: full })
              : undefined
          return (
            <tr key={entry.name} className={row}>
              <td className={`${cell} sm:pl-4 max-sm:w-full`}>
                {open ? (
                  <button type="button" onClick={open} className={opener}>
                    {label}
                  </button>
                ) : (
                  <span className="flex min-w-0 items-center gap-2">{label}</span>
                )}
              </td>
              <td className={`${cell} text-right text-muted-foreground tabular-nums`}>
                {secret ? (
                  <span className="type-meta">{t("files.hidden")}</span>
                ) : entry.size === undefined || entry.size === null || directory ? (
                  "—"
                ) : (
                  size(entry.size)
                )}
              </td>
              <td className={`${cell} text-muted-foreground`}>
                <Ago iso={isoOf(entry.modified)} />
              </td>
              <td className={`${cell} sm:pr-4 text-right max-sm:ml-auto`}>
                <RowMenu
                  place={place}
                  files={files}
                  mount={mount}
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
  mount,
  entry,
  path,
  onDialog,
}: {
  place: Place
  files: Files
  mount?: Mount
  entry: Entry
  path: string
  onDialog: (dialog: Dialogs) => void
}) {
  const t = useT()
  if (mount?.kind === "secret") return null
  const file = entry.type === "file"
  const fixed = !mount || mount.readOnly || holdsMount(files.mounts, path)
  if (!file && fixed) return null
  return (
    <Menu>
      <MenuTrigger
        render={
          <Button variant="ghost" size="icon-xs" aria-label={t("files.actionsFor", entry.name)} />
        }
      >
        <DotsThreeIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent align="end">
        {file ? (
          <>
            <MenuItem onClick={() => onDialog({ kind: "preview", path })}>
              <EyeIcon aria-hidden="true" />
              {t("files.preview")}
            </MenuItem>
            <MenuItem render={<a href={contentUrl(place, path)} download={entry.name} />}>
              <DownloadSimpleIcon aria-hidden="true" />
              {t("files.download")}
            </MenuItem>
          </>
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
