import { useQueries, useQuery } from "@tanstack/react-query"
import { useState, type KeyboardEvent, type ReactNode } from "react"
import DownloadIcon from "~icons/ph/download-simple"

import { toProblem, type Problem as ProblemBody } from "@/api/client"
import type { Listed } from "@/api/file-pages"
import { Contents } from "@/components/files/contents"
import type { FileSource } from "@/components/files/source"
import { useSize } from "@/components/files/uploads"
import type { Question } from "@/components/files/use-writes"
import { Problem } from "@/components/problem"
import { useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"

function Ask({
  title,
  children,
  problem,
  actions,
  onClose,
}: {
  title: string
  children: ReactNode
  problem?: ProblemBody
  actions: ReactNode
  onClose: () => void
}) {
  const t = useT()
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent>
        <div className="pb-5">
          <DialogHeader closeLabel={t("common.close")}>
            <DialogTitle className="wrap-anywhere">{title}</DialogTitle>
            <DialogDescription>{children}</DialogDescription>
            {problem ? <Problem problem={problem} /> : null}
          </DialogHeader>
        </div>
        <DialogFooter>{actions}</DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** What goes with the folders, which is counted before they can be deleted. */
function useCounted(source: FileSource, folders: Listed[]) {
  const t = useT()
  const size = useSize()
  const { count } = source
  const counts = useQueries({ queries: count ? folders.map((f) => count(f.path)) : [] })
  const known = counts.flatMap((c) => (c.data ? [c.data] : []))
  const files = known.reduce((sum, c) => sum + c.files, 0)
  const bytes = known.reduce((sum, c) => sum + c.bytes, 0)
  const sentence = () => {
    if (folders.length === 0) return t("files.deleteForever")
    if (!count) return t("files.deleteInside")
    if (known.length < counts.length) return t("files.counting")
    return known.some((c) => c.more)
      ? t("files.deleteMore", files)
      : t("files.deleteCounted", files, size(bytes))
  }
  return {
    ready: known.length === counts.length,
    error: counts.find((c) => c.isError)?.error,
    sentence: sentence(),
  }
}

export function DeleteDialog({
  source,
  entries,
  onDelete,
  onClose,
}: {
  source: FileSource
  entries: Listed[]
  onDelete: () => Promise<void>
  onClose: () => void
}) {
  const t = useT()
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState<ProblemBody>()
  const counted = useCounted(
    source,
    entries.filter((e) => e.folder),
  )
  const risk = source.risk?.(entries.map((e) => e.path))
  const [only] = entries
  const run = async () => {
    setBusy(true)
    setProblem(undefined)
    try {
      await onDelete()
    } catch (error) {
      setProblem(toProblem(error))
      setBusy(false)
    }
  }
  return (
    <Ask
      title={
        entries.length === 1 && only
          ? t("files.deleteTitle", only.name)
          : t("files.deleteMany", entries.length)
      }
      problem={problem ?? (counted.error ? toProblem(counted.error) : undefined)}
      onClose={() => (busy ? undefined : onClose())}
      actions={
        <>
          <Button variant="ghost" size="sm" disabled={busy} onClick={onClose}>
            {t("plan.cancel")}
          </Button>
          <Button
            variant="destructive"
            size="sm"
            disabled={busy || !counted.ready}
            onClick={() => void run()}
          >
            {t(busy ? "files.deleting" : "files.delete")}
          </Button>
        </>
      }
    >
      {risk ? <span className="mb-1 block">{risk}</span> : null}
      {counted.error ? null : counted.sentence}
    </Ask>
  )
}

const SHOWN = 5

export function TakenDialog({ question: { names, folder, answer } }: { question: Question }) {
  const t = useT()
  const [only] = names
  const shown = names.slice(0, SHOWN)
  return (
    <Ask
      title={
        names.length === 1 && only ? t("files.taken", only) : t("files.takenMany", names.length)
      }
      onClose={() => answer(undefined)}
      actions={
        <>
          <Button variant="ghost" size="sm" onClick={() => answer("skip")}>
            {t("files.skip")}
          </Button>
          <Button variant="secondary" size="sm" onClick={() => answer("both")}>
            {t("files.keepBoth")}
          </Button>
          {folder ? null : (
            <Button variant="destructive" size="sm" onClick={() => answer("replace")}>
              {t("files.replace")}
            </Button>
          )}
        </>
      }
    >
      {names.length > 1 ? (
        <span className="mb-1 block wrap-anywhere">
          {t("files.takenNames", shown, names.length - shown.length)}
        </span>
      ) : null}
      {t(folder ? "files.replaceFolder" : "files.replaceForever")}
    </Ask>
  )
}

/** A file without leaving the list: Space closes it, and the arrows go to the file beside it. */
export function PreviewDialog({
  source,
  entry,
  onStep,
  onOpen,
  onClose,
}: {
  source: FileSource
  entry: Listed
  onStep: (by: 1 | -1) => void
  onOpen: () => void
  onClose: () => void
}) {
  const t = useT()
  const { locale } = useI18n()
  const size = useSize()
  const shows = source.allows(entry).has("preview")
  const body = useQuery({ ...source.read(entry.path), enabled: shows })
  const href = source.download(entry)
  const bytes = entry.size ?? body.data?.size
  const about = [
    bytes === undefined ? undefined : size(bytes),
    entry.modified && formatAgo(entry.modified, locale),
  ].filter((part) => part !== undefined)
  const steps: Record<string, () => void> = {
    " ": onClose,
    ArrowDown: () => onStep(1),
    ArrowUp: () => onStep(-1),
  }
  const onKeyDown = (event: KeyboardEvent) => {
    const step = steps[event.key]
    // Space on a button or a link is that button's.
    if (!step || (event.key === " " && event.target instanceof HTMLButtonElement)) return
    event.preventDefault()
    step()
  }
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent className="sm:max-w-2xl" onKeyDown={onKeyDown}>
        <DialogHeader closeLabel={t("common.close")}>
          <DialogTitle className="wrap-anywhere">{entry.name}</DialogTitle>
          <DialogDescription>{t("files.about", about)}</DialogDescription>
        </DialogHeader>
        <DialogBody>
          <div className="h-80 overflow-auto rounded-md border border-main bg-muted/30">
            {shows ? (
              <Contents name={entry.name} body={body}>
                {(text) => (
                  <pre className="p-4 type-mono leading-relaxed text-main" translate="no">
                    {text}
                  </pre>
                )}
              </Contents>
            ) : (
              <p className="flex h-full items-center justify-center p-6 text-center text-sm text-secondary">
                {t("files.previewHidden")}
              </p>
            )}
          </div>
        </DialogBody>
        <DialogFooter>
          {href ? (
            <Button
              variant="ghost"
              size="sm"
              render={<a href={href} download={entry.name} aria-label={t("files.download")} />}
            >
              <DownloadIcon aria-hidden="true" />
              {t("files.download")}
            </Button>
          ) : null}
          <Button size="sm" onClick={onOpen}>
            {t("files.open")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
