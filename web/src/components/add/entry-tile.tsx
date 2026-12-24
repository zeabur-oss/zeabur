import ArchiveIcon from "~icons/ph/archive"
import DatabaseIcon from "~icons/ph/database"
import GitBranchIcon from "~icons/ph/git-branch"
import PackageIcon from "~icons/ph/package"
import StackIcon from "~icons/ph/stack"
import UploadSimpleIcon from "~icons/ph/upload-simple"

import { useOpenAdd } from "@/components/add/open-add"
import { entryTestid, type AddEntry } from "@/components/add/menu"
import { useOpenComponent } from "@/components/component-installs"
import { useT } from "@/i18n"
import type { AddWhat } from "@/lib/adding"
import type { Icon } from "@/lib/icon"
import { cn } from "@/lib/utils"
import { ActionTile } from "@zeabur-oss/design-system/components/action-tile"

const icons: Partial<Record<AddWhat, Icon>> = {
  image: PackageIcon,
  git: GitBranchIcon,
  upload: UploadSimpleIcon,
  compose: StackIcon,
  objectStorage: ArchiveIcon,
}

/** What choosing an entry does: it opens the form, or the install of what the cluster lacks.
 * Nothing when the person's role or the cluster closes it. */
export function useChoose(project: string) {
  const install = useOpenComponent()
  const open = useOpenAdd()
  return (entry: AddEntry, start?: string) => {
    if (!entry.gate.open) return undefined
    if (entry.why === undefined) return () => open(project, entry.what, start)
    const missing = entry.install
    return missing ? () => install(missing.id) : undefined
  }
}

/** An entry with its icon; `detail` replaces the line on what it is for. */
export function EntryTile({
  entry,
  onClick,
  detail,
}: {
  entry: AddEntry
  onClick?: () => void
  detail?: string
}) {
  const t = useT()
  const TileIcon = icons[entry.what] ?? DatabaseIcon
  return (
    <ActionTile
      data-testid={`${entryTestid(entry.what)}-tile`}
      onClick={onClick}
      disabled={!onClick}
    >
      <TileIcon aria-hidden="true" />
      <span className="flex max-w-full min-w-0 flex-col gap-1">
        <span className={cn(entry.why !== undefined && "text-muted-foreground")}>
          {entry.label}
        </span>
        {detail ? (
          <span className="type-mono break-all text-secondary" translate="no">
            {detail}
          </span>
        ) : null}
        {detail && entry.why === undefined ? null : (
          <span className="type-meta font-normal text-muted-foreground">
            {entry.why ?? t(`add.card.${entry.what}`)}
          </span>
        )}
      </span>
    </ActionTile>
  )
}
