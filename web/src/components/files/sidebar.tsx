import { useInfiniteQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Listed } from "@/api/file-pages"
import { sorted } from "@/components/files/entries"
import { EntryIcon } from "@/components/files/icons"
import type { FileSource, Place } from "@/components/files/source"
import type { Dropping } from "@/components/files/use-dropping"
import { useT } from "@/i18n"
import { within } from "@/api/paths"
import { cn } from "@/lib/utils"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"

const row =
  "flex h-8 w-full min-w-0 items-center gap-2 rounded-md text-left text-sm transition-colors"
const chosen = "bg-v2-surface-hover font-medium text-main"
const quiet = "text-secondary hover:bg-v2-surface-hover hover:text-main"
const heading = "px-2 pt-1 pb-1.5 text-xs font-medium text-secondary"

export function Sidebar({
  picker,
  title,
  places,
  dropping,
  children,
}: {
  /** Whose files these are. */
  picker?: ReactNode
  title: string
  places: Place[]
  dropping?: Dropping
  /** The folders. */
  children?: ReactNode
}) {
  return (
    <nav
      aria-label={title}
      className="hidden w-56 shrink-0 flex-col gap-3 overflow-y-auto border-r border-main bg-muted/30 p-2 @2xl:flex"
    >
      {picker}
      <div>
        <p className={heading}>{title}</p>
        <ul>
          {places.map((place) => (
            <li key={place.key}>
              <button
                type="button"
                {...(place.folder === undefined ? undefined : dropping?.onto(place.folder))}
                aria-current={place.current ? "true" : undefined}
                title={place.folder ?? place.name}
                onClick={place.onOpen}
                className={cn(
                  row,
                  "px-2",
                  place.current ? chosen : quiet,
                  place.folder !== undefined &&
                    dropping?.over === place.folder &&
                    "bg-(--brand-soft)",
                )}
              >
                <EntryIcon name={place.name} folder mark={place.mark} />
                <span className="min-w-0 flex-1 truncate" translate="no">
                  {place.name}
                </span>
                {place.note ? (
                  <span className="shrink-0 text-xs font-normal text-secondary">{place.note}</span>
                ) : null}
              </button>
            </li>
          ))}
        </ul>
      </div>
      {children}
    </nav>
  )
}

/** The places as a menu, where there is no room for the sidebar. */
export function PlacesMenu({
  title,
  places,
  named,
}: {
  title: string
  places: Place[]
  /** Shows the name of the one open. */
  named: boolean
}) {
  const current = places.find((p) => p.current)
  if (places.length < 2) return null
  return (
    <Menu>
      <MenuTrigger
        render={
          <Button
            variant="ghost"
            size={named ? "sm" : "icon-sm"}
            aria-label={named && current ? `${title} ${current.name}` : title}
          />
        }
      >
        <EntryIcon name="" folder mark={current?.mark} />
        {named && current ? (
          <>
            <span className="max-w-32 truncate" translate="no">
              {current.name}
            </span>
            <CaretDownIcon aria-hidden="true" data-icon="inline-end" />
          </>
        ) : null}
      </MenuTrigger>
      <MenuContent align="start">
        {places.map((place) => (
          <MenuItem key={place.key} onClick={place.onOpen}>
            <EntryIcon name={place.name} folder mark={place.mark} />
            <span className="min-w-0 flex-1 truncate" translate="no">
              {place.name}
            </span>
            {place.note ? <span className="text-xs text-secondary">{place.note}</span> : null}
          </MenuItem>
        ))}
      </MenuContent>
    </Menu>
  )
}

interface TreeProps {
  source: FileSource
  /** The folder on screen. */
  at: string
  /** A place shows it already as the one open. */
  marked: boolean
  dropping: Dropping
  onOpen: (folder: string) => void
  onMenu: (entry: Listed, point: { x: number; y: number }) => void
}

export function Tree(props: TreeProps) {
  const t = useT()
  const top = useInfiniteQuery(props.source.list("/"))
  const folders = top.data?.pages.some((page) => page.items.some((e) => e.folder))
  if (top.isSuccess && !folders) return null
  return (
    <div>
      <p className={heading}>{t("files.folders")}</p>
      <Branches {...props} folder="/" depth={0} />
    </div>
  )
}

function Branches({ folder, depth, ...props }: TreeProps & { folder: string; depth: number }) {
  const list = useInfiniteQuery(props.source.list(folder))
  const folders = (list.data?.pages ?? [])
    .flatMap((page) => page.items)
    .filter((e) => e.folder && e.opens)
  return (
    <ul>
      {sorted(folders, { by: "name", down: false }).map((entry) => (
        <Branch key={entry.path} {...props} entry={entry} depth={depth} />
      ))}
    </ul>
  )
}

function Caret({ name, open, onClick }: { name: string; open: boolean; onClick: () => void }) {
  const t = useT()
  return (
    <button
      type="button"
      aria-label={t(open ? "files.collapse" : "files.expand", name)}
      aria-expanded={open}
      onClick={onClick}
      className="-mr-2 flex size-6 shrink-0 items-center justify-center text-tertiary hover:text-main"
    >
      <CaretRightIcon
        aria-hidden="true"
        className={cn("size-3 motion-safe:transition-transform", open && "rotate-90")}
      />
    </button>
  )
}

function Branch({ entry, depth, ...props }: TreeProps & { entry: Listed; depth: number }) {
  const { source, at, marked, dropping, onOpen, onMenu } = props
  // Open on the way to the folder on screen, until the person closes it.
  const [toggled, setToggled] = useState<boolean>()
  const leads = at !== entry.path && within(at, entry.path)
  const open = toggled ?? leads
  const here = at === entry.path
  return (
    <li>
      <div
        {...dropping.onto(entry.path)}
        onContextMenu={(event) => {
          event.preventDefault()
          event.stopPropagation()
          onMenu(entry, { x: event.clientX, y: event.clientY })
        }}
        className={cn(
          row,
          "pr-2 pl-(--indent)",
          here && !marked ? chosen : quiet,
          dropping.over === entry.path && "bg-(--brand-soft)",
        )}
        style={{ "--indent": `${depth * 0.75}rem` }}
      >
        <Caret name={entry.name} open={open} onClick={() => setToggled(!open)} />
        <button
          type="button"
          aria-current={here ? "true" : undefined}
          onClick={() => onOpen(entry.path)}
          className="flex min-w-0 flex-1 items-center gap-2 self-stretch text-left"
        >
          <EntryIcon name={entry.name} folder mark={source.mark(entry.path)} />
          <span className="truncate" translate="no">
            {entry.name}
          </span>
        </button>
      </div>
      {open ? <Branches {...props} folder={entry.path} depth={depth + 1} /> : null}
    </li>
  )
}
