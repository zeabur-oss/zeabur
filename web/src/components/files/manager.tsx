// A file manager as a desktop has one, for whatever `FileSource` it is given.
import { useId, useRef, useState, type ReactNode } from "react"
import * as z from "zod/mini"

import type { Listed } from "@/api/file-pages"
import { DeleteDialog, PreviewDialog, TakenDialog } from "@/components/files/dialogs"
import { idOf, sorted, type Order } from "@/components/files/entries"
import { FolderView } from "@/components/files/folder"
import { FilesFrame, toolbarRow } from "@/components/files/frame"
import type { Point } from "@/components/files/list"
import { PointMenu, type Item, type Opened } from "@/components/files/menus"
import { PlacesMenu, Sidebar, Tree } from "@/components/files/sidebar"
import type { At, FileSource, Place } from "@/components/files/source"
import { Status } from "@/components/files/status"
import {
  AddMenu,
  Moves,
  PathField,
  SearchField,
  ViewSwitch,
  type View,
} from "@/components/files/toolbar"
import { UploadProgress } from "@/components/files/uploads"
import { useDropping, type Dropping } from "@/components/files/use-dropping"
import { useEntries } from "@/components/files/use-entries"
import { useItems, type Clip } from "@/components/files/use-items"
import { useKeys } from "@/components/files/use-keys"
import { sameAt, usePane, useTrail, type Pane } from "@/components/files/use-pane"
import { useSelection } from "@/components/files/use-selection"
import { useWrites, type Writes } from "@/components/files/use-writes"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { join, nameOf, parentOf } from "@/api/paths"
import { persisted } from "@/lib/stores"
import { cn } from "@/lib/utils"
import { Button } from "@zeabur-oss/design-system/components/button"

const views = persisted<View>("zeabur.files.view", z.enum(["list", "icons"]), "list")

const pathOf = ({ folder, file }: At) => (file === undefined ? folder : join(folder, file))

/** The browser's file picker: `open` shows it, and `input` goes in the page. */
function useFilePicker(onFiles: (files: File[]) => void) {
  const picker = useRef<HTMLInputElement>(null)
  return {
    open: () => picker.current?.click(),
    input: (
      <input
        ref={picker}
        type="file"
        multiple
        hidden
        onChange={(event) => {
          const chosen = [...(event.target.files ?? [])]
          event.target.value = ""
          if (chosen.length > 0) onFiles(chosen)
        }}
      />
    ),
  }
}

/** How many entries stand side by side. */
function acrossOf(view: View, id: string): number {
  const tiles = document.getElementById(`${id}-0`)?.parentElement
  if (view === "list" || !tiles) return 1
  return getComputedStyle(tiles).gridTemplateColumns.split(" ").length
}

function FolderTools({
  find,
  making,
  why,
  onFind,
  onList,
}: {
  find?: string
  making: Item[]
  why?: string
  onFind: (text: string | undefined) => void
  onList: () => void
}) {
  const searching = find !== undefined
  return (
    <>
      <SearchField text={find} onText={onFind} onList={onList} />
      <ViewSwitch
        view={views.useValue()}
        onView={views.set}
        className={searching ? "hidden @2xl:flex" : undefined}
      />
      <AddMenu
        items={making}
        why={making.length > 0 ? undefined : why}
        className={cn("ml-1", searching && "hidden @2xl:inline-flex")}
      />
    </>
  )
}

/** The toolbar: where the files are, and what can be done with the folder. */
function Bar({
  source,
  at,
  find,
  picker,
  places,
  dropping,
  making,
  tools,
  children,
  onUp,
  onBack,
  onForward,
  onGo,
  onFind,
  onList,
}: {
  source: FileSource
  at: At
  find?: string
  /** Both stand in the toolbar only where there is no sidebar. */
  picker?: ReactNode
  places: ReactNode
  dropping: Dropping
  making: Item[]
  /** Where an open file puts its actions. */
  tools: ReactNode
  children: ReactNode
  onUp?: () => void
  onBack?: () => void
  onForward?: () => void
  onGo: (at: At) => void
  onFind: (text: string | undefined) => void
  onList: () => void
}) {
  return (
    <div className={toolbarRow}>
      {picker ? <span className="flex min-w-0 @2xl:hidden">{picker}</span> : null}
      <Moves onBack={onBack} onForward={onForward} onUp={onUp} />
      <div className="order-last flex w-full min-w-0 items-center gap-1 @2xl:order-none @2xl:w-auto @2xl:flex-1">
        <span className="flex @2xl:hidden">{places}</span>
        <PathField source={source} at={at} dropping={dropping} onGo={onGo} />
      </div>
      <div className="ml-auto flex shrink-0 items-center gap-1">
        {tools}
        {at.file === undefined ? (
          <FolderTools
            find={find}
            making={making}
            why={source.why}
            onFind={onFind}
            onList={onList}
          />
        ) : null}
      </div>
      {children}
    </div>
  )
}

/** The file `by` places from another, folders left out; -1 when there is none. */
const beside = (rows: Listed[], entry: Listed, by: 1 | -1) => {
  const files = rows.filter((r) => !r.folder && r.opens)
  const next = files[files.findIndex((r) => idOf(r) === idOf(entry)) + by]
  return next ? rows.indexOf(next) : -1
}

/** Going somewhere, by itself or along the way back. */
function useGoing({
  at,
  pane,
  onGo,
  focus,
}: {
  at: At
  pane: Pane
  onGo: (at: At) => void
  focus: () => void
}) {
  const trail = useTrail(at)
  const step = (to: At) => {
    onGo(to)
    focus()
  }
  const go = (to: At) => {
    if (!sameAt(at, to)) {
      trail.visit(to)
      return step(to)
    }
    pane.set({ selected: [], find: undefined })
    focus()
  }
  const path = pathOf(at)
  const along = (to: At | undefined) => to && (() => step(to))
  return {
    go,
    back: along(trail.back),
    forward: along(trail.forward),
    up: path === "/" ? undefined : () => go({ folder: parentOf(path) }),
    open: ({ path, name, folder, opens }: Listed) => {
      if (opens) go(folder ? { folder: path } : { folder: parentOf(path), file: name })
    },
  }
}

/** Typing the name of an entry, or of one that is made once it has a name. */
function useNaming({
  pane,
  folder,
  writes,
  searching,
  onGo,
  focus,
}: {
  pane: Pane
  folder: string
  writes: Writes
  searching: boolean
  onGo: (at: At) => void
  focus: () => void
}) {
  const { draft } = pane
  const apply = async (entry: Listed, name: string | undefined) => {
    if (!name) return undefined
    if (draft) return await writes.make({ ...draft, path: join(folder, name) })
    return name === entry.name ? undefined : await writes.rename(entry, name)
  }
  return {
    rename: (entry: Listed) => {
      // One of the tree's folders is renamed where its own folder lists it.
      const where = searching ? folder : parentOf(entry.path)
      if (where !== folder) onGo({ folder: where })
      pane.setIn(where, { naming: idOf(entry), selected: [idOf(entry)] })
    },
    make: async (kind: "file" | "folder") => {
      const path = join(folder, await writes.nameFor(folder, kind === "folder"))
      const draft = { path, folder: kind === "folder" }
      pane.set({ draft, naming: idOf(draft), find: undefined })
    },
    finish: async (entry: Listed, name: string | undefined) => {
      const wrong = await apply(entry, name)
      if (wrong) return wrong
      pane.set({ naming: undefined, draft: undefined })
      focus()
      return undefined
    },
  }
}

/** The menu of an entry, of all the chosen ones when it is among them, or of the folder. */
function useMenu({
  pane,
  rows,
  chosen,
  items,
}: {
  pane: Pane
  rows: Listed[]
  chosen: Listed[]
  items: Pick<ReturnType<typeof useItems>, "forEntries" | "forFolder">
}) {
  const [opened, setOpened] = useState<Opened>()
  return {
    opened,
    close: () => setOpened(undefined),
    ofEntry: (entry: Listed, point: Point, align: Opened["align"] = "start") => {
      const id = idOf(entry)
      const among = chosen.some((e) => idOf(e) === id)
      // One of the tree's folders may not be in the list.
      if (!among && rows.some((r) => idOf(r) === id)) pane.set({ selected: [id], anchor: id })
      setOpened({ ...point, align, groups: items.forEntries(among ? chosen : [entry]) })
    },
    ofFolder: (point: Point) => {
      pane.clear()
      setOpened({ ...point, align: "start", groups: items.forFolder })
    },
  }
}

/** Whether the open place is the folder, so that the tree does not mark it too. */
const isPlace = (places: Place[], folder: string) =>
  folder !== "/" && places.some((p) => p.current && p.folder === folder)

/** The ids that a paste takes away from where they are. */
const cutPaths = (clip: Clip | undefined) => (clip?.how === "move" ? clip.entries.map(idOf) : [])

/** What is uploading, and what went wrong. */
function Troubles({ writes }: { writes: Writes }) {
  const t = useT()
  return (
    <>
      {writes.uploads.length > 0 ? (
        <UploadProgress uploads={writes.uploads} onDismiss={writes.dismissUploads} />
      ) : null}
      {writes.problem ? (
        <div className="flex flex-col items-start gap-2">
          <Problem problem={writes.problem} />
          <Button variant="ghost" size="xs" onClick={writes.dismiss}>
            {t("common.close")}
          </Button>
        </div>
      ) : null}
    </>
  )
}

/** A look into the chosen file, or the question before these are deleted. */
type Asked = "preview" | Listed[]

function Asking({
  asked,
  source,
  rows,
  only,
  onAsked,
  onOpen,
  onLook,
  onDelete,
}: {
  asked: Asked | undefined
  source: FileSource
  rows: Listed[]
  only?: Listed
  onAsked: (asked: Asked | undefined) => void
  onOpen: (entry: Listed) => void
  onLook: (index: number) => void
  onDelete: (entries: Listed[]) => Promise<void>
}) {
  const close = () => onAsked(undefined)
  if (Array.isArray(asked))
    return (
      <DeleteDialog
        source={source}
        entries={asked}
        onDelete={() => onDelete(asked)}
        onClose={close}
      />
    )
  if (!asked || !only) return null
  return (
    <PreviewDialog
      source={source}
      entry={only}
      onStep={(by) => onLook(beside(rows, only, by))}
      onOpen={() => {
        close()
        onOpen(only)
      }}
      onClose={close}
    />
  )
}

/** What is on screen, and everything that can be done with it. */
function useManager({
  source,
  at,
  order,
  onGo,
  onAsked,
  focus,
}: {
  source: FileSource
  at: At
  order: Order
  onGo: (at: At) => void
  onAsked: (asked: Asked) => void
  /** Puts the keyboard in the list. */
  focus: () => void
}) {
  const id = useId()
  const { folder, file } = at
  const pane = usePane(folder)
  const view = views.useValue()
  const [clip, setClip] = useState<Clip>()

  const read = useEntries(source, folder, pane)
  const rows = sorted(read.entries, order)
  const selection = useSelection(pane, rows, (index) => `${id}-${index}`)
  const { chosen, cursor, goTo } = selection

  const writes = useWrites(source, { onPlaced: pane.placed, onGone: pane.gone })
  const naming = useNaming({ pane, folder, writes, searching: read.searching, onGo, focus })
  const takes = (into: string) =>
    !writes.busy && !source.why && source.allows({ path: into, folder: true }).has("add")

  const going = useGoing({ at, pane, onGo, focus })
  const upload = (files: File[], into = folder) => void writes.upload(files, into)
  const chooser = useFilePicker((files) => upload(files))
  const dropping = useDropping({
    takes,
    onMove: (entries, into) => void writes.transfer(entries, into, "move"),
    onFiles: upload,
  })
  const items = useItems({
    source,
    folder,
    rows,
    clip,
    takes,
    writes,
    onClip: setClip,
    onOpen: going.open,
    onPreview: () => onAsked("preview"),
    onDelete: onAsked,
    onRename: naming.rename,
    onMake: naming.make,
    onUpload: chooser.open,
    onAll: selection.all,
  })

  const menu = useMenu({ pane, rows, chosen, items })
  const onKeyDown = useKeys({
    ...(file === undefined ? { rows, onAll: selection.all, ...items.byKey(chosen) } : { rows: [] }),
    index: cursor,
    across: acrossOf(view, id),
    onIndex: goTo,
    onEscape: () => pane.set({ selected: [], find: undefined }),
    onUp: going.up,
    onBack: going.back,
    onForward: going.forward,
  })

  return {
    id,
    pane,
    view,
    clip,
    read,
    rows,
    writes,
    naming,
    takes,
    going,
    chooser,
    dropping,
    items,
    menu,
    selection,
    onKeyDown,
  }
}

export function FileManager({
  source,
  at,
  places,
  placesTitle,
  picker,
  renderProblem,
  onGo,
}: {
  source: FileSource
  at: At
  places: Place[]
  placesTitle: string
  /** Whose files these are, above the places. */
  picker?: ReactNode
  /** A folder that cannot be read. */
  renderProblem: (error: unknown) => ReactNode
  onGo: (at: At) => void
}) {
  const [tools, setTools] = useState<HTMLElement | null>(null)
  const [order, setOrder] = useState<Order>({ by: "name", down: false })
  const [asked, setAsked] = useState<Asked>()
  const box = useRef<HTMLDivElement>(null)
  const focus = () => box.current?.focus({ preventScroll: true })
  const { folder, file } = at
  const {
    id,
    pane,
    view,
    clip,
    read,
    rows,
    writes,
    naming,
    takes,
    going,
    chooser,
    dropping,
    items,
    menu,
    selection,
    onKeyDown,
  } = useManager({ source, at, order, onGo, onAsked: setAsked, focus })
  const { chosen, cursor, goTo } = selection
  const { go, open } = going
  const path = pathOf(at)
  const current: Listed = { path, name: nameOf(path), folder: false, opens: true }
  return (
    <div className="@container flex min-w-0 flex-col gap-3" onKeyDown={onKeyDown}>
      <Troubles writes={writes} />
      <FilesFrame
        toolbar={
          <Bar
            source={source}
            at={at}
            find={pane.find}
            picker={picker}
            places={<PlacesMenu title={placesTitle} places={places} named={!picker} />}
            dropping={dropping}
            making={items.making}
            onBack={going.back}
            onForward={going.forward}
            onUp={going.up}
            onGo={go}
            onFind={(text) => pane.set({ find: text, selected: [] })}
            onList={() => {
              focus()
              goTo(0)
            }}
            tools={<span ref={setTools} className="contents" />}
          >
            {chooser.input}
          </Bar>
        }
        sidebar={
          <Sidebar picker={picker} title={placesTitle} places={places} dropping={dropping}>
            <Tree
              source={source}
              at={folder}
              marked={isPlace(places, folder)}
              dropping={dropping}
              onOpen={(next) => go({ folder: next })}
              onMenu={menu.ofEntry}
            />
          </Sidebar>
        }
        footer={
          <Status
            source={source}
            at={at}
            entry={rows.find((r) => !r.folder && r.path === path)}
            chosen={chosen}
            shown={rows.length}
            read={read}
            busy={writes.busy}
          />
        }
      >
        {file === undefined ? (
          <FolderView
            ref={box}
            source={source}
            id={id}
            folder={folder}
            rows={rows}
            read={read}
            find={pane.find}
            view={view}
            order={order}
            onOrder={(next) => {
              setOrder(next)
              focus()
            }}
            selected={pane.selected}
            cursor={cursor}
            cut={cutPaths(clip)}
            naming={pane.naming}
            dropping={dropping}
            takes={takes(folder)}
            renderProblem={renderProblem}
            onChoose={selection.choose}
            onOpen={open}
            onMenu={menu.ofEntry}
            onNamed={naming.finish}
            onChooseFiles={chooser.open}
            onClear={pane.clear}
            onFolderMenu={menu.ofFolder}
          />
        ) : (
          <div className="min-h-0 flex-1">
            <source.Document
              key={path}
              source={source}
              path={path}
              tools={tools}
              onSaved={() => writes.saved(path)}
              onDelete={() => setAsked([current])}
            />
          </div>
        )}
      </FilesFrame>
      <PointMenu
        opened={menu.opened}
        onClose={menu.close}
        focusAfter={() => (pane.naming ? false : box.current)}
      />
      {writes.question ? <TakenDialog question={writes.question} /> : null}
      <Asking
        asked={asked}
        onAsked={setAsked}
        source={source}
        rows={rows}
        only={chosen.length === 1 ? chosen[0] : undefined}
        onOpen={open}
        onLook={goTo}
        onDelete={async (entries) => {
          await writes.remove(entries)
          setAsked(undefined)
          go({ folder })
        }}
      />
    </div>
  )
}
