// A file manager as a desktop has one, for whatever `FileSource` it is given.
import { useInfiniteQuery, useQuery } from "@tanstack/react-query"
import { useDeferredValue, useId, useRef, useState, type ReactNode, type RefObject } from "react"
import * as z from "zod/mini"
import SearchIcon from "~icons/ph/magnifying-glass"
import UploadIcon from "~icons/ph/upload-simple"

import { nothingFound, type Listed } from "@/api/file-pages"
import { Nothing } from "@/components/files/contents"
import { DeleteDialog, PreviewDialog, TakenDialog } from "@/components/files/dialogs"
import { sorted, type Order } from "@/components/files/entries"
import { FilesFrame, toolbarRow } from "@/components/files/frame"
import { Rows, type Point } from "@/components/files/list"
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
import { useDropping } from "@/components/files/use-dropping"
import { useItems, type Clip } from "@/components/files/use-items"
import { useKeys } from "@/components/files/use-keys"
import { usePane, useTrail } from "@/components/files/use-pane"
import { useWrites, type Placed } from "@/components/files/use-writes"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { join, nameOf, parentOf } from "@/lib/paths"
import { persisted } from "@/lib/stores"
import { cn } from "@/lib/utils"
import { Button } from "@zeabur-oss/design-system/components/button"

const views = persisted<View>("zeabur.files.view", z.enum(["list", "icons"]), "list")

/** The folder's entries, the one being made, those made here that its pages read so far leave out, and
 * the search. */
function useEntries(
  source: FileSource,
  folder: string,
  { find, made, draft }: { find?: string; made: Placed[]; draft?: Placed },
) {
  const text = useDeferredValue(find?.trim() ?? "")
  const list = useInfiniteQuery(source.list(folder))
  const below = useQuery({
    ...(source.find && text ? source.find(folder, text) : nothingFound),
    enabled: source.find !== undefined && text !== "",
  })
  const pages = list.data?.pages ?? []
  const read = pages.flatMap((page) => page.items)
  const known = new Set(read.map((e) => e.path))
  const added = [...(list.hasNextPage ? made : []), ...(draft ? [draft] : [])]
    .filter((e) => !known.has(e.path))
    .map((e): Listed => ({ ...e, name: nameOf(e.path), opens: true }))
  const here = [...read, ...added]
  const searching = text !== ""
  const wide = searching && source.find !== undefined
  const matching = here.filter((e) => e.name.toLowerCase().includes(text.toLowerCase()))
  const from = wide ? below : list
  return {
    list,
    searching,
    entries: wide ? (below.data?.items ?? []) : searching ? matching : here,
    pending: from.isPending,
    error: from.error,
    /** The folder's size when only its first entries are read. */
    total: searching ? undefined : pages.at(-1)?.total,
    /** The search stopped early. */
    cut: wide && below.data?.more === true,
    /** Only the pages read so far are searched. */
    partly: searching && !wide && list.hasNextPage,
  }
}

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

/** How many tiles stand side by side. */
function acrossOf(list: RefObject<HTMLElement | null>, id: string): number {
  const first = document.getElementById(`${id}-0`)
  const tiles = first?.parentElement
  if (!tiles || !list.current) return 1
  return getComputedStyle(tiles).gridTemplateColumns.split(" ").length
}

type Asked = { kind: "delete"; entries: Listed[] } | { kind: "preview" }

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
  const t = useT()
  const id = useId()
  const box = useRef<HTMLDivElement>(null)
  const [tools, setTools] = useState<HTMLElement | null>(null)
  const { folder, file } = at
  const pane = usePane(folder)
  const { selected, naming, find, draft } = pane
  const trail = useTrail(at)
  const [order, setOrder] = useState<Order>({ by: "name", down: false })
  const view = views.useValue()
  const [clip, setClip] = useState<Clip>()
  const [menu, setMenu] = useState<Opened>()
  const [asked, setAsked] = useState<Asked>()

  const focus = () => box.current?.focus({ preventScroll: true })
  const read = useEntries(source, folder, pane)
  const rows = sorted(read.entries, order)
  const chosen = rows.filter((r) => selected.includes(r.path))
  const cursor = rows.findIndex((r) => r.path === selected.at(-1))
  const path = file === undefined ? folder : join(folder, file)

  const writes = useWrites(source, {
    onPlaced: (into, entries) => {
      if (into === folder) pane.placed(entries)
    },
  })
  const free = !writes.busy
  const takes = (into: string) =>
    free && !source.why && source.allows({ path: into, folder: true }).has("add")

  const go = (next: At) => {
    if (next.folder === folder && next.file === file) pane.set({ selected: [], find: undefined })
    else {
      trail.visit(next)
      onGo(next)
    }
    focus()
  }
  const step = (to: At) => {
    onGo(to)
    focus()
  }
  const open = (entry: Listed) => {
    if (!entry.opens) return
    if (entry.folder) go({ folder: entry.path })
    else go({ folder: parentOf(entry.path), file: entry.name })
  }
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
    onOpen: open,
    onPreview: () => setAsked({ kind: "preview" }),
    onDelete: (entries) => setAsked({ kind: "delete", entries }),
    onRename: (entry) => {
      const parent = parentOf(entry.path)
      if (parent !== folder && !read.searching) onGo({ folder: parent })
      pane.setIn(read.searching ? folder : parent, {
        naming: entry.path,
        selected: [entry.path],
      })
    },
    onMake: async (kind) => {
      const path = join(folder, await writes.nameFor(folder, kind === "folder"))
      pane.set({ draft: { path, folder: kind === "folder" }, naming: path, find: undefined })
    },
    onUpload: chooser.open,
    onAll: () => pane.set({ selected: rows.map((r) => r.path) }),
  })

  const openMenu = (groups: Item[][], point: Point, align: Opened["align"] = "start") =>
    setMenu({ ...point, align, groups })
  const menuOf = (entry: Listed, point: Point, align?: "end") => {
    const among = selected.includes(entry.path) ? chosen : [entry]
    if (rows.some((r) => r.path === entry.path) && !selected.includes(entry.path))
      pane.set({ selected: [entry.path], anchor: entry.path })
    openMenu(items.forEntries(among), point, align)
  }

  const goTo = (index: number, extend = false) => {
    const row = rows[index]
    if (!row) return
    if (extend) {
      const start = rows.findIndex((r) => r.path === pane.anchor)
      const [from, to] =
        start < 0 ? [index, index] : [Math.min(start, index), Math.max(start, index)]
      const range = rows.slice(from, to + 1).map((r) => r.path)
      pane.set({ selected: [...range.filter((p) => p !== row.path), row.path] })
    } else pane.set({ selected: [row.path], anchor: row.path })
    document.getElementById(`${id}-${index}`)?.scrollIntoView({ block: "nearest" })
  }

  const only = chosen.length === 1 ? chosen[0] : undefined
  const keyItems = items.byKey(chosen)
  const onKeyDown = useKeys({
    rows: file === undefined ? rows : [],
    index: cursor,
    across: view === "icons" ? acrossOf(box, id) : 1,
    onIndex: goTo,
    ...(file === undefined ? keyItems : undefined),
    onAll: () => {
      if (file === undefined) pane.set({ selected: rows.map((r) => r.path) })
    },
    onEscape: () => pane.set({ selected: [], find: undefined }),
    onUp: path === "/" ? undefined : () => go({ folder: parentOf(path) }),
    onBack: trail.back && (() => trail.back && step(trail.back)),
    onForward: trail.forward && (() => trail.forward && step(trail.forward)),
  })

  const lookAt = (by: 1 | -1) => {
    const files = rows.filter((r) => !r.folder && r.opens)
    const next = files[files.findIndex((r) => r.path === only?.path) + by]
    if (next) goTo(rows.indexOf(next))
  }
  const current: Listed = { path, name: nameOf(path), folder: false, opens: true }
  const list = () => {
    if (read.pending)
      return (
        <div className="p-4">
          <LoadingRows label={t("files.loading")} />
        </div>
      )
    if (read.error && rows.length === 0)
      return <div className="p-4">{renderProblem(read.error)}</div>
    if (rows.length > 0)
      return (
        <Rows
          source={source}
          id={id}
          folder={folder}
          rows={rows}
          view={view}
          order={order}
          onOrder={(next) => {
            setOrder(next)
            focus()
          }}
          selected={selected}
          cut={clip?.how === "move" ? clip.entries.map((e) => e.path) : []}
          naming={naming}
          dropping={dropping}
          onChoose={(entry, event) => {
            if ("pointerType" in event.nativeEvent && event.nativeEvent.pointerType === "touch")
              return open(entry)
            const index = rows.indexOf(entry)
            if (event.shiftKey) return goTo(index, true)
            if (event.metaKey || event.ctrlKey)
              return pane.set({
                anchor: entry.path,
                selected: selected.includes(entry.path)
                  ? selected.filter((p) => p !== entry.path)
                  : [...selected, entry.path],
              })
            goTo(index)
          }}
          onOpen={open}
          onMenu={menuOf}
          onNamed={async (entry, name) => {
            const wrong = draft
              ? await writes.make({ ...draft, path: name ? join(folder, name) : draft.path })
              : name
                ? await writes.rename(entry, name)
                : undefined
            if (wrong) return wrong
            pane.set({ naming: undefined, draft: undefined })
            focus()
            return undefined
          }}
        />
      )
    if (read.searching) return <Nothing icon={SearchIcon} title={t("files.notFound", find ?? "")} />
    if (!takes(folder)) return <Nothing icon={UploadIcon} title={t("files.empty")} />
    return (
      <Nothing
        icon={UploadIcon}
        title={t("files.dropHere")}
        action={
          <Button variant="secondary" size="sm" onClick={chooser.open}>
            {t("files.choose")}
          </Button>
        }
      />
    )
  }

  return (
    <div className="@container flex min-w-0 flex-col gap-3" onKeyDown={onKeyDown}>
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
      <FilesFrame
        toolbar={
          <div className={toolbarRow}>
            {picker ? <span className="flex min-w-0 @2xl:hidden">{picker}</span> : null}
            <Moves
              onBack={trail.back && (() => trail.back && step(trail.back))}
              onForward={trail.forward && (() => trail.forward && step(trail.forward))}
              onUp={path === "/" ? undefined : () => go({ folder: parentOf(path) })}
            />
            <div className="order-last flex w-full min-w-0 items-center gap-1 @2xl:order-none @2xl:w-auto @2xl:flex-1">
              <span className="flex @2xl:hidden">
                <PlacesMenu title={placesTitle} places={places} named={!picker} />
              </span>
              <PathField source={source} at={at} dropping={dropping} onGo={go} />
            </div>
            <div className="ml-auto flex shrink-0 items-center gap-1">
              <span ref={setTools} className="contents" />
              {file === undefined ? (
                <>
                  <SearchField
                    text={find}
                    onText={(text) => pane.set({ find: text, selected: [] })}
                    onList={() => {
                      focus()
                      goTo(0)
                    }}
                  />
                  <ViewSwitch
                    view={view}
                    onView={views.set}
                    className={find === undefined ? undefined : "hidden @2xl:flex"}
                  />
                  <AddMenu
                    items={items.making}
                    why={items.making.length > 0 ? undefined : source.why}
                    className={cn("ml-1", find !== undefined && "hidden @2xl:inline-flex")}
                  />
                </>
              ) : null}
            </div>
            {chooser.input}
          </div>
        }
        sidebar={
          <Sidebar picker={picker} title={placesTitle} places={places} dropping={dropping}>
            <Tree
              source={source}
              at={folder}
              marked={places.some((p) => p.current && p.folder === folder && folder !== "/")}
              dropping={dropping}
              onOpen={(next) => go({ folder: next })}
              onMenu={menuOf}
            />
          </Sidebar>
        }
        footer={
          <Status
            source={source}
            at={at}
            entry={rows.find((r) => r.path === path)}
            chosen={chosen}
            shown={rows.length}
            read={read}
            busy={writes.busy}
          />
        }
      >
        {file === undefined ? (
          <div
            ref={box}
            role="grid"
            tabIndex={0}
            aria-label={t("files.list")}
            aria-multiselectable
            aria-activedescendant={cursor < 0 ? undefined : `${id}-${cursor}`}
            {...dropping.onto(folder)}
            onClick={pane.clear}
            onContextMenu={(event) => {
              event.preventDefault()
              pane.clear()
              openMenu(items.forFolder, { x: event.clientX, y: event.clientY })
            }}
            className={cn(
              "min-h-0 flex-1 overflow-auto outline-none select-none",
              // The row the keyboard is at shows it.
              cursor < 0 && "focus-inset",
              dropping.over === folder && "bg-(--brand-soft)",
            )}
          >
            {list()}
          </div>
        ) : (
          <div className="min-h-0 flex-1">
            <source.Document
              key={path}
              source={source}
              path={path}
              tools={tools}
              onDelete={() => setAsked({ kind: "delete", entries: [current] })}
            />
          </div>
        )}
      </FilesFrame>
      <PointMenu
        opened={menu}
        onClose={() => setMenu(undefined)}
        focusAfter={() => (naming === undefined && box.current ? box.current : false)}
      />
      {writes.question ? <TakenDialog question={writes.question} /> : null}
      {asked?.kind === "delete" ? (
        <DeleteDialog
          source={source}
          entries={asked.entries}
          onDelete={async () => {
            await writes.remove(asked.entries)
            setAsked(undefined)
            pane.clear()
            if (file !== undefined) onGo({ folder })
          }}
          onClose={() => setAsked(undefined)}
        />
      ) : null}
      {asked?.kind === "preview" && only ? (
        <PreviewDialog
          source={source}
          entry={only}
          onStep={lookAt}
          onOpen={() => {
            setAsked(undefined)
            open(only)
          }}
          onClose={() => setAsked(undefined)}
        />
      ) : null}
    </div>
  )
}
