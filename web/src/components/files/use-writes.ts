import { useState } from "react"
import { toast } from "sonner"

import { ApiError, toProblem, type Problem } from "@/api/client"
import type { Listed } from "@/api/file-pages"
import { queryClient } from "@/api/queries"
import { freeName, goingTo } from "@/components/files/entries"
import type { FileSource } from "@/components/files/source"
import { useSize, type Upload } from "@/components/files/uploads"
import { useT } from "@/i18n"
import { join, nameOf, parentOf } from "@/api/paths"

/** An entry made, moved or uploaded here. */
export type Placed = Pick<Listed, "path" | "folder">

/** What to do with a name that is taken. */
export type Answer = "skip" | "both" | "replace"

export interface Question {
  names: string[]
  answer: (answer: Answer | undefined) => void
}

/** A change that can be taken back, and how. */
interface Step {
  back: () => Promise<void>
}

/** One message at a time: an earlier one would offer to take back what a later change is built on. */
const DONE = "files-done"

const conflict = (error: unknown) => error instanceof ApiError && error.status === 409

/** What is in a folder: the names already read, or asked for one by one when it has more. */
async function namesIn(source: FileSource, folder: string) {
  const pages = (await queryClient.infiniteQuery(source.list(folder))).pages
  const names = new Set(pages.flatMap((page) => page.items).map((entry) => entry.name))
  const last = pages.at(-1)
  const all = last?.next === undefined && last?.total === undefined
  return {
    add: (name: string) => names.add(name),
    has: async (name: string) =>
      names.has(name) || (!all && (await source.locate(join(folder, name))) !== undefined),
  }
}

type Names = Awaited<ReturnType<typeof namesIn>>

/** Where each thing goes in a folder once its taken names are answered for; `replace` when it takes
 * the place of what is there. */
async function* placed<T>(
  things: readonly T[],
  folder: string,
  names: Names,
  answer: Answer,
  of: (thing: T) => { name: string; folder: boolean; own: boolean },
): AsyncGenerator<{ thing: T; to: string; replace: boolean }> {
  for (const thing of things) {
    const { name, folder: isFolder, own } = of(thing)
    const taken = await names.has(name)
    if (taken && !own && answer === "skip") continue
    const replace = taken && !own && answer === "replace"
    const free = taken && !replace ? await freeName(name, isFolder, names.has) : name
    names.add(free)
    yield { thing, to: join(folder, free), replace }
  }
}

/** The changes a file manager makes, one at a time, and taking them back. */
export function useWrites(
  source: FileSource,
  {
    onPlaced,
    onGone,
  }: {
    onPlaced: (folder: string, entries: Placed[]) => void
    /** The entry is no longer at its path, but at `to` when it was moved. */
    onGone: (entry: Placed, to?: string) => void
  },
) {
  const t = useT()
  const size = useSize()
  /** What is under way, in a sentence. */
  const [busy, setBusy] = useState<string>()
  const [problem, setProblem] = useState<Problem>()
  const [question, setQuestion] = useState<Question>()
  const [uploads, setUploads] = useState<Upload[]>([])
  const [steps, setSteps] = useState<Step[]>([])

  const move = async (entry: Placed, to: string, replace: boolean) => {
    await source.move(entry.path, to, replace)
    onGone(entry, to)
  }
  const discard = async (entry: Placed) => {
    await source.remove(entry)
    onGone(entry)
  }

  const run = async (sentence: string, change: () => Promise<void>) => {
    setBusy(sentence)
    setProblem(undefined)
    try {
      await change()
    } catch (error) {
      setProblem(toProblem(error))
    }
    await source.refresh()
    setBusy(undefined)
  }

  const takeBack = (step: Step) => {
    setSteps((all) => all.filter((s) => s !== step))
    void run(t("files.undoing"), async () => {
      await step.back()
      toast.success(t("files.undone"), { id: DONE, action: undefined })
    })
  }

  /** Says what was done and offers to take it back; without `back`, nothing before it can be. */
  const did = (sentence: string, back?: Step["back"]) => {
    if (!back) {
      setSteps([])
      toast.success(sentence, { id: DONE, action: undefined })
      return
    }
    const step = { back }
    setSteps((all) => [...all, step])
    toast.success(sentence, {
      id: DONE,
      action: { label: t("files.undo"), onClick: () => takeBack(step) },
    })
  }

  /** Asks about the names that are taken; nothing when the person closes the question. */
  const answerFor = async (names: Names, wanted: string[]): Promise<Answer | undefined> => {
    const taken: string[] = []
    for (const name of wanted) if (await names.has(name)) taken.push(name)
    if (taken.length === 0) return "both"
    return await new Promise((resolve) => {
      setQuestion({
        names: taken,
        answer: (answer) => {
          setQuestion(undefined)
          resolve(answer)
        },
      })
    })
  }

  const what = (paths: string[]) => {
    const [only] = paths
    return paths.length === 1 && only ? nameOf(only) : t("files.items", paths.length)
  }

  const transfer = async (entries: readonly Listed[], folder: string, how: "move" | "copy") => {
    const going = goingTo(entries, folder, { moving: how === "move" })
    if (going.length === 0) return
    const paths = going.map((e) => e.path)
    const own = (e: Listed) => parentOf(e.path) === folder
    await run(t(`files.${how}Running`, what(paths), folder), async () => {
      const names = await namesIn(source, folder)
      const answer = await answerFor(
        names,
        going.filter((e) => !own(e)).map((e) => e.name),
      )
      if (!answer) return
      const done: { from: Listed; to: string }[] = []
      let replaced = false
      const finish = () => {
        if (done.length === 0) return
        const back = async () => {
          for (const { from, to } of done.toReversed()) {
            const there = { path: to, folder: from.folder }
            await (how === "move" ? move(there, from.path, false) : discard(there))
          }
        }
        const paths = done.map((d) => d.to)
        did(t(`files.${how}Done`, what(paths), folder), replaced ? undefined : back)
        onPlaced(
          folder,
          done.map((d) => ({ path: d.to, folder: d.from.folder })),
        )
      }
      const targets = placed(going, folder, names, answer, (e) => ({ ...e, own: own(e) }))
      try {
        for await (const { thing, to, replace } of targets) {
          await (how === "move" ? move(thing, to, replace) : source.copy(thing.path, to, replace))
          replaced ||= replace
          done.push({ from: thing, to })
        }
      } finally {
        finish()
      }
    })
  }

  /** Renames an entry in its folder; says when the name is taken. */
  const rename = async (entry: Listed, name: string): Promise<"taken" | undefined> => {
    const to = join(parentOf(entry.path), name)
    let taken = false
    await run(t("files.renameRunning", entry.name), async () => {
      try {
        await move(entry, to, false)
      } catch (error) {
        if (!conflict(error)) throw error
        taken = true
        return
      }
      did(t("files.renamed", name), async () => {
        await move({ path: to, folder: entry.folder }, entry.path, false)
      })
      onPlaced(parentOf(entry.path), [{ path: to, folder: entry.folder }])
    })
    return taken ? "taken" : undefined
  }

  /** A free name for a new file or folder. */
  const nameFor = async (folder: string, isFolder: boolean) => {
    const { has } = await namesIn(source, folder)
    return await freeName(isFolder ? "new-folder" : "new-file.txt", isFolder, has)
  }

  /** Makes an empty file or folder; says when its name is taken. */
  const make = async ({ path, folder: isFolder }: Placed): Promise<"taken" | undefined> => {
    const folder = parentOf(path)
    let taken = false
    await run(t("files.making"), async () => {
      taken = await (await namesIn(source, folder)).has(nameOf(path))
      if (taken) return
      await (isFolder
        ? source.makeFolder(path)
        : source.write(path, new File([], nameOf(path)), { replace: false }))
      onPlaced(folder, [{ path, folder: isFolder }])
    })
    return taken ? "taken" : undefined
  }

  const upload = async (files: File[], folder: string) => {
    const { largest } = source
    if (largest !== undefined && files.some((f) => f.size > largest)) {
      toast.error(t("files.uploadTooLarge", size(largest)))
      return
    }
    await run(t("files.uploading", files.length), async () => {
      const names = await namesIn(source, folder)
      const answer = await answerFor(
        names,
        files.map((f) => f.name),
      )
      if (!answer) return
      const sent: Placed[] = []
      let failed = false
      let shown: Upload[] = files.map((f) => ({ name: f.name, size: f.size, done: 0 }))
      const update = (file: File, change: Partial<Upload>) => {
        shown = shown.map((u, i) => (files[i] === file ? { ...u, ...change } : u))
        setUploads(shown)
      }
      setUploads(shown)
      const targets = placed(files, folder, names, answer, (f) => ({
        name: f.name,
        folder: false,
        own: false,
      }))
      for await (const { thing: file, to, replace } of targets) {
        try {
          await source.write(to, file, { replace, onProgress: (done) => update(file, { done }) })
          update(file, { state: "done", done: file.size })
          sent.push({ path: to, folder: false })
        } catch (error) {
          failed = true
          update(file, { state: "failed", problem: toProblem(error) })
        }
      }
      // A failed one stays on screen with its problem.
      setUploads(failed ? shown.filter((u) => u.state) : [])
      if (sent.length === 0) return
      if (answer === "replace") setSteps([])
      toast.success(t("files.uploadsDone", sent.length, folder), { id: DONE, action: undefined })
      onPlaced(folder, sent)
    })
  }

  /** Deletes the entries; the caller shows what went wrong. */
  const remove = async (entries: readonly Listed[]) => {
    try {
      for (const entry of entries) await discard(entry)
      const paths = entries.map((e) => e.path)
      did(t("files.deleted", what(paths)))
    } finally {
      await source.refresh()
    }
  }

  return {
    busy,
    problem,
    dismiss: () => setProblem(undefined),
    question,
    uploads,
    dismissUploads: () => setUploads([]),
    canUndo: steps.length > 0,
    undo: () => {
      const last = steps.at(-1)
      if (last && !busy) takeBack(last)
    },
    transfer,
    rename,
    nameFor,
    make,
    upload,
    remove,
    /** Taking back an earlier change could delete the new contents. */
    saved: (path: string) => did(t("files.saved", nameOf(path))),
  }
}

export type Writes = ReturnType<typeof useWrites>
