import { useQuery } from "@tanstack/react-query"
import { useBlocker } from "@tanstack/react-router"
import { lazy, Suspense, useState, type ReactNode } from "react"
import { createPortal } from "react-dom"
import { toast } from "sonner"
import DownloadIcon from "~icons/ph/download-simple"
import TrashIcon from "~icons/ph/trash"

import { toProblem, type Problem as ProblemBody } from "@/api/client"
import { queryClient } from "@/api/queries"
import { Contents } from "@/components/files/contents"
import { toLineFeeds, withLineEndsOf } from "@/components/files/entries"
import type { DocumentProps } from "@/components/files/source"
import { Tool } from "@/components/files/toolbar"
import { LeaveDialog } from "@/components/leave-dialog"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { nameOf } from "@/api/paths"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

const Code = lazy(() => import("@/components/files/code").then((m) => ({ default: m.Code })))

/** What was typed, beside the text it was typed over; nothing while the file is as it was read. */
export function useDraft() {
  const [draft, setDraft] = useState<{ original: string; text: string; replaced?: string }>()
  const behind = (version: string | undefined) =>
    draft?.replaced !== undefined && version === draft.replaced
  return {
    original: draft?.original,
    text: draft?.text,
    /** Whether `version` is still the one that the last save replaced: another save has to wait
     * for the next read. */
    behind,
    /** Whether `file`, read at `version`, is not what was typed over. */
    stale: (file: string | undefined, version: string | undefined) =>
      draft !== undefined && file !== undefined && !behind(version) && file !== draft.original,
    type: (original: string, text: string) =>
      setDraft((was) => {
        const over = was?.original ?? original
        return text === toLineFeeds(over) ? undefined : { ...was, original: over, text }
      }),
    drop: () => setDraft(undefined),
    /** `text` is now the file's, in place of version `replaced`; what was typed since then stays. */
    saved: (text: string, file: string, replaced?: string) =>
      setDraft((was) =>
        was && was.text !== text ? { original: file, text: was.text, replaced } : undefined,
      ),
  }
}

export type Draft = ReturnType<typeof useDraft>

export function DownloadTool({ href, name }: { href: string; name: string }) {
  const t = useT()
  return (
    <Tooltip content={t("files.downloadFile")}>
      <Button
        variant="muted"
        size="icon-sm"
        render={<a href={href} download={name} aria-label={t("files.downloadFile")} />}
      >
        <DownloadIcon aria-hidden="true" />
      </Button>
    </Tooltip>
  )
}

/** An open file: its actions in the toolbar, or Cancel and Save once something was typed. */
export function DocumentShell({
  path,
  tools,
  actions,
  draft,
  save,
  notice,
  children,
}: {
  path: string
  tools: HTMLElement | null
  actions: ReactNode
  draft: Draft
  save: {
    button?: ReactNode
    label: string
    busy: boolean
    disabled?: boolean
    run: (original: string, text: string) => void
  }
  /** Said above the text. */
  notice?: ReactNode
  children: ReactNode
}) {
  const t = useT()
  const { original, text } = draft
  const typed = text !== undefined && original !== undefined
  const leaving = useBlocker({
    shouldBlockFn: () => typed,
    enableBeforeUnload: () => typed,
    withResolver: true,
  })
  return (
    <div className="flex h-full flex-col">
      {tools
        ? createPortal(
            typed ? (
              <>
                <Button variant="ghost" size="sm" disabled={save.busy} onClick={draft.drop}>
                  {t("plan.cancel")}
                </Button>
                {save.button ?? (
                  <Button
                    size="sm"
                    disabled={save.busy || save.disabled}
                    onClick={() => save.run(original, text)}
                  >
                    {save.label}
                  </Button>
                )}
              </>
            ) : (
              actions
            ),
            tools,
          )
        : null}
      {notice ? <div className="border-b border-main px-4 py-3">{notice}</div> : null}
      <div className="min-h-0 flex-1 overflow-auto">{children}</div>
      {leaving.status === "blocked" ? (
        <LeaveDialog
          title={t("files.unsaved", nameOf(path))}
          onStay={leaving.reset}
          onLeave={leaving.proceed}
        >
          {t("files.leaveBody")}
        </LeaveDialog>
      ) : null}
    </div>
  )
}

/** The file's text in the editor. */
export function DocumentText({
  path,
  text,
  readOnly,
  draft,
}: {
  path: string
  text: string
  readOnly: boolean
  draft: Draft
}) {
  const t = useT()
  return (
    <Suspense
      fallback={
        <div className="p-4">
          <LoadingRows label={t("files.loading")} />
        </div>
      }
    >
      <Code
        key={String(readOnly)}
        label={t("files.contents", nameOf(path))}
        text={draft.text ?? toLineFeeds(text)}
        readOnly={readOnly}
        onChange={(typed) => draft.type(text, typed)}
      />
    </Suspense>
  )
}

function useDocumentSave(source: DocumentProps["source"], path: string, draft: Draft) {
  const t = useT()
  const name = nameOf(path)
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState<ProblemBody | "changed">()
  const run = async (original: string, text: string) => {
    setBusy(true)
    setProblem(undefined)
    try {
      const now = await queryClient.query(source.read(path))
      if (now.text !== original) {
        setProblem("changed")
        return
      }
      const saved = withLineEndsOf(original, text)
      const file = new File([saved], name, { type: now.type })
      await source.write(now.path, file, { replace: true })
      await source.refresh()
      draft.saved(text, saved)
      toast.success(t("files.saved", name))
    } catch (error) {
      setProblem(toProblem(error))
    } finally {
      setBusy(false)
    }
  }
  const notice =
    !problem || draft.text === undefined ? undefined : problem === "changed" ? (
      <p role="alert" className="text-sm text-warn-strong">
        {t("files.changedMeanwhile")}
      </p>
    ) : (
      <Problem problem={problem} />
    )
  return { busy, run, notice }
}

/** A file saved in place, unless it is no longer the one that was opened. */
export function PlainDocument({
  source,
  path,
  tools,
  onDelete,
  saveButton,
}: DocumentProps & { saveButton?: (draft: Draft, busy: boolean, run?: () => void) => ReactNode }) {
  const t = useT()
  const name = nameOf(path)
  const body = useQuery(source.read(path))
  const draft = useDraft()
  const { busy, run, notice } = useDocumentSave(source, path, draft)
  const entry = { path, name, folder: false, opens: true }
  const href = body.isError ? undefined : source.download(entry)
  // A link may lead to a file of another mount.
  const real = body.data?.path ?? path
  const { original, text } = draft
  const allows = source.allows({ path: real, folder: false })
  return (
    <DocumentShell
      path={path}
      tools={tools}
      draft={draft}
      save={{
        button:
          original !== undefined && text !== undefined && path === real
            ? saveButton?.(
                draft,
                busy,
                allows.has("edit") ? () => void run(original, text) : undefined,
              )
            : undefined,
        label: t("files.save"),
        busy,
        run: (original, text) => void run(original, text),
      }}
      notice={notice}
      actions={
        <>
          {href ? <DownloadTool href={href} name={name} /> : null}
          {source.allows(entry).has("delete") ? (
            <Tool label={t("files.deleteThis")} icon={TrashIcon} onClick={onDelete} />
          ) : null}
        </>
      }
    >
      <Contents
        name={name}
        body={body}
        action={
          href ? (
            <Button
              variant="secondary"
              size="sm"
              render={<a href={href} download={name} aria-label={t("files.downloadFile")} />}
            >
              <DownloadIcon aria-hidden="true" />
              {t("files.downloadFile")}
            </Button>
          ) : undefined
        }
      >
        {(text) => (
          <DocumentText
            path={path}
            text={text}
            readOnly={!allows.has("edit") && !(saveButton && path === real)}
            draft={draft}
          />
        )}
      </Contents>
    </DocumentShell>
  )
}
