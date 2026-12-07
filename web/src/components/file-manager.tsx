// The parts of a file manager that the container's files and a bucket's files share: the
// breadcrumb, the dialogs, the preview, the table's classes, the write buttons and the upload
// progress.
import type { UseQueryResult } from "@tanstack/react-query"
import { useRef, useState, type ReactNode } from "react"
import ArrowUpIcon from "~icons/ph/arrow-up"
import CaretRightIcon from "~icons/ph/caret-right"
import DownloadSimpleIcon from "~icons/ph/download-simple"
import FolderPlusIcon from "~icons/ph/folder-plus"
import UploadSimpleIcon from "~icons/ph/upload-simple"
import WarningFillIcon from "~icons/ph/warning-fill"
import XIcon from "~icons/ph/x"

import { ApiError, localProblem, toProblem, type Problem as ProblemBody } from "@/api/client"
import { REQUEST_HEADERS } from "@/auth/session"
import { FormField } from "@/components/form-field"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useI18n, useT } from "@/i18n"
import { formatSize } from "@/lib/format"
import { cn } from "@/lib/utils"

export function useSize() {
  const { locale } = useI18n()
  return (bytes: number) => formatSize(bytes, locale)
}

const head = "px-3 py-2 text-left type-meta font-medium text-muted-foreground whitespace-nowrap"
export const cell = "px-3 py-2 align-middle max-sm:p-0"
const thead = "border-b bg-muted/30 max-sm:hidden"
export const row =
  "max-sm:flex max-sm:flex-wrap max-sm:items-center max-sm:gap-x-3 max-sm:gap-y-1 max-sm:px-4 max-sm:py-3"
export const opener =
  "flex max-w-full min-w-0 items-center gap-2 rounded-sm text-left hover:underline disabled:no-underline"

function WriteButton({
  why,
  label,
  icon,
  primary,
  onClick,
}: {
  why?: string
  label: string
  icon: ReactNode
  primary?: boolean
  onClick: () => void
}) {
  const button = (
    <Button
      variant={primary ? "default" : "outline"}
      size="sm"
      disabled={Boolean(why)}
      onClick={onClick}
    >
      <span aria-hidden="true" data-icon="inline-start" className="contents">
        {icon}
      </span>
      {label}
    </Button>
  )
  return why ? (
    <Tooltip content={why}>
      <span className="inline-flex">{button}</span>
    </Tooltip>
  ) : (
    button
  )
}

function DialogBar({ title, mono }: { title: ReactNode; mono?: boolean }) {
  const t = useT()
  return (
    <div className="flex items-center gap-2 border-b px-6 py-3">
      <div className="min-w-0 flex-1 truncate">
        <DialogTitle>
          <span
            className={cn("block truncate", mono && "font-mono")}
            translate={mono ? "no" : undefined}
          >
            {title}
          </span>
        </DialogTitle>
      </div>
      <DialogClose
        render={
          <Button variant="ghost" size="icon-sm" className="-mr-1" aria-label={t("common.close")} />
        }
      >
        <XIcon aria-hidden="true" />
      </DialogClose>
    </div>
  )
}

/** A confirmation: what happens, the warning that goes with the mount, and the button that does it. */
export function Confirm({
  title,
  children,
  action,
  destructive,
  busy,
  ready = true,
  problem,
  onConfirm,
  onClose,
}: {
  title: ReactNode
  children: ReactNode
  action: string
  destructive?: boolean
  busy: boolean
  /** Whether the action can run yet; unlike `busy`, the dialog still closes. */
  ready?: boolean
  problem?: ProblemBody
  onConfirm: () => void
  onClose: () => void
}) {
  const t = useT()
  return (
    <Dialog open onOpenChange={(open) => (open || busy ? undefined : onClose())}>
      <DialogContent variant="compact">
        <form
          className="flex min-h-0 flex-1 flex-col"
          onSubmit={(event) => {
            event.preventDefault()
            if (ready && !busy) onConfirm()
          }}
        >
          <DialogBar title={title} />
          <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-6 py-4 text-sm">
            {children}
            {problem ? <Problem problem={problem} /> : null}
          </div>
          <div className="flex items-center justify-end gap-2 border-t px-6 py-3">
            <Button type="button" variant="ghost" size="sm" onClick={onClose} disabled={busy}>
              {t("plan.cancel")}
            </Button>
            <Button
              type="submit"
              variant={destructive ? "destructive" : "default"}
              size="sm"
              disabled={busy || !ready}
            >
              {action}
            </Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  )
}

export interface Upload {
  name: string
  size: number
  done: number
  state: "waiting" | "sending" | "done" | "failed"
  problem?: ProblemBody
}

export function UploadProgress({
  uploads,
  onDismiss,
}: {
  uploads: Upload[]
  onDismiss: () => void
}) {
  const t = useT()
  const size = useSize()
  const finished = uploads.every((u) => u.state === "done" || u.state === "failed")
  return (
    <Card variant="list" aria-live="polite">
      <div className="flex min-h-11 items-center gap-2 px-4">
        <UploadSimpleIcon aria-hidden="true" className="size-4 text-muted-foreground" />
        <h2 className="min-w-0 flex-1 truncate text-sm font-medium">
          {finished ? t("files.uploadsDone", uploads.length) : t("files.uploading", uploads.length)}
        </h2>
        {finished ? (
          <Button variant="ghost" size="xs" onClick={onDismiss}>
            {t("common.close")}
          </Button>
        ) : null}
      </div>
      <ul className="flex flex-col divide-y">
        {uploads.map((upload) => {
          const share =
            upload.size === 0 ? (upload.state === "done" ? 1 : 0) : upload.done / upload.size
          return (
            <li key={upload.name} className="flex flex-col gap-1.5 px-4 py-2.5">
              <div className="flex items-center gap-3 text-sm">
                <span className="min-w-0 flex-1 truncate font-mono" translate="no">
                  {upload.name}
                </span>
                <span className="type-meta text-muted-foreground tabular-nums">
                  {upload.state === "done"
                    ? t("files.uploaded")
                    : upload.state === "waiting"
                      ? t("files.waiting")
                      : upload.state === "failed"
                        ? t("files.failed")
                        : t("files.of", size(upload.done), size(upload.size))}
                </span>
              </div>
              {upload.problem ? (
                <Problem problem={upload.problem} />
              ) : (
                <div
                  className="h-1 overflow-hidden rounded-full bg-muted"
                  role="progressbar"
                  aria-label={upload.name}
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={Math.round(share * 100)}
                >
                  <div
                    className={cn(
                      "h-full w-(--share) rounded-full",
                      upload.state === "done" ? "bg-ok" : "bg-progress",
                    )}
                    style={{ "--share": `${share * 100}%` }}
                  />
                </div>
              )}
            </li>
          )
        })}
      </ul>
    </Card>
  )
}

/** PUTs `body` as raw bytes with progress, and resolves to the answer's text; the browser sets
 * `Content-Length`. */
export function putBytes(url: string, body: Blob, onProgress: (done: number) => void) {
  return new Promise<string>((resolve, reject) => {
    const request = new XMLHttpRequest()
    request.open("PUT", url)
    for (const [name, value] of Object.entries(REQUEST_HEADERS))
      request.setRequestHeader(name, value)
    request.upload.onprogress = (event) => onProgress(event.loaded)
    request.onload = () => {
      if (request.status >= 200 && request.status < 300) return resolve(request.responseText)
      let problem: ProblemBody
      try {
        problem = JSON.parse(request.responseText) as ProblemBody
      } catch {
        problem = localProblem(request.status, `The server answered ${request.status}.`)
      }
      reject(new ApiError(request.status, problem))
    }
    request.onerror = () => reject(new ApiError(0, localProblem(0, "The upload was cut off.")))
    request.send(body)
  })
}

/** The head of a folder's listing: name, size, modified time and actions. */
export function EntryTableHead() {
  const t = useT()
  return (
    <thead className={thead}>
      <tr>
        <th className={`${head} sm:pl-4`}>{t("files.name")}</th>
        <th className={`${head} w-28 text-right`}>{t("files.size")}</th>
        <th className={`${head} w-36`}>{t("files.modified")}</th>
        <th className={`${head} w-14 sm:pr-4`}>
          <span className="sr-only">{t("files.actions")}</span>
        </th>
      </tr>
    </thead>
  )
}

export function FileTableHead() {
  const t = useT()
  return (
    <thead className={thead}>
      <tr>
        <th className={`${head} sm:w-1/2 sm:pl-4`}>{t("files.path")}</th>
        <th className={head}>{t("files.what")}</th>
        <th className={`${head} sm:pr-4 text-right`}>
          <span className="sr-only">{t("files.keeps")}</span>
        </th>
      </tr>
    </thead>
  )
}

/** New folder and Upload, with the file picker Upload opens. */
export function WriteActions({
  why,
  onFolder,
  onFiles,
}: {
  why?: string
  onFolder: () => void
  onFiles: (files: File[]) => void
}) {
  const t = useT()
  const picker = useRef<HTMLInputElement>(null)
  return (
    <>
      <WriteButton
        why={why}
        label={t("files.newFolder")}
        icon={<FolderPlusIcon />}
        onClick={onFolder}
      />
      <WriteButton
        why={why}
        label={t("files.upload")}
        icon={<UploadSimpleIcon />}
        primary
        onClick={() => picker.current?.click()}
      />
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
    </>
  )
}

/** Runs a write once, then `refresh`; keeps its problem for the dialog to show. */
export function useWrite(refresh: () => Promise<unknown>, onDone: () => void) {
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState<ProblemBody>()
  const run = async (write: () => Promise<unknown>) => {
    setBusy(true)
    setProblem(undefined)
    try {
      await write()
      await refresh()
      onDone()
    } catch (error) {
      setProblem(toProblem(error))
    } finally {
      setBusy(false)
    }
  }
  return { busy, problem, run }
}

/** Sends the files one at a time with `sendOne`, telling `onProgress` how each goes. */
async function sendAll(
  chosen: File[],
  sendOne: (file: File, onProgress: (done: number) => void) => Promise<unknown>,
  onProgress: (uploads: Upload[]) => void,
) {
  const state: Upload[] = chosen.map((f) => ({
    name: f.name,
    size: f.size,
    done: 0,
    state: "waiting",
  }))
  const update = (index: number, change: Partial<Upload>) => {
    const current = state[index]
    if (!current) return
    state[index] = { ...current, ...change }
    onProgress([...state])
  }
  onProgress([...state])
  for (const [index, file] of chosen.entries()) {
    update(index, { state: "sending" })
    try {
      await sendOne(file, (done) => update(index, { done }))
      update(index, { state: "done", done: file.size })
    } catch (error) {
      update(index, { state: "failed", problem: toProblem(error) })
    }
  }
}

/** The files chosen to upload, with the ones that replace a file of the same name marked. */
function ChosenFiles({ chosen, existing }: { chosen: File[]; existing: Set<string> }) {
  const t = useT()
  const size = useSize()
  const replacing = chosen.filter((f) => existing.has(f.name))
  return (
    <>
      <ul className="flex flex-col divide-y rounded-lg border">
        {chosen.map((file) => (
          <li key={file.name} className="flex items-center gap-3 px-3 py-2">
            <span className="min-w-0 flex-1 truncate font-mono" translate="no">
              {file.name}
            </span>
            {existing.has(file.name) ? (
              <span className="type-meta text-warn-strong">{t("files.replaces")}</span>
            ) : null}
            <span className="type-meta text-muted-foreground tabular-nums">{size(file.size)}</span>
          </li>
        ))}
      </ul>
      {replacing.length > 0 ? (
        <Alert variant="warn" role="note">
          <WarningFillIcon aria-hidden="true" />
          <AlertDescription>{t("files.replaceWarning", replacing.length)}</AlertDescription>
        </Alert>
      ) : null}
    </>
  )
}

/** One step of a breadcrumb. A `plain` label is a word of the interface, not a name. */
export interface Crumb<T> {
  at: T
  label: string
  plain?: boolean
}

/** The path as a breadcrumb, with Up to the crumb before the last, and the folder's actions. */
export function Crumbs<T>({
  crumbs,
  onOpen,
  actions,
}: {
  crumbs: Crumb<T>[]
  onOpen: (at: T) => void
  actions?: ReactNode
}) {
  const t = useT()
  const up = crumbs.at(-2)
  return (
    <div className="flex min-h-11 flex-wrap items-center gap-x-2 gap-y-1.5 px-3 py-1.5">
      {up ? (
        <Button
          variant="ghost"
          size="icon-xs"
          aria-label={t("files.up")}
          onClick={() => onOpen(up.at)}
        >
          <ArrowUpIcon aria-hidden="true" />
        </Button>
      ) : null}
      <nav aria-label={t("files.location")} className="min-w-0 flex-1">
        <ol className="flex min-w-0 flex-wrap items-center gap-0.5 text-sm">
          {crumbs.map((crumb, index) => (
            <li
              key={index}
              className={cn("flex min-w-0 items-center gap-0.5", !crumb.plain && "font-mono")}
              translate={crumb.plain ? undefined : "no"}
            >
              {index === crumbs.length - 1 ? (
                <span aria-current="location" className="truncate px-2 font-medium">
                  {crumb.label}
                </span>
              ) : (
                <>
                  <Button variant="ghost" size="xs" onClick={() => onOpen(crumb.at)}>
                    {crumb.label}
                  </Button>
                  <CaretRightIcon aria-hidden="true" className="size-3 text-muted-foreground" />
                </>
              )}
            </li>
          ))}
        </ol>
      </nav>
      {actions ? <div className="flex items-center gap-1.5 max-sm:w-full">{actions}</div> : null}
    </div>
  )
}

/** What the server says of a file to preview. */
interface PreviewData {
  size: number
  tooLarge: boolean
  text?: string | null
  image?: boolean
}

/** A file's first megabyte of text, or its image, in a panel; anything else says to download it. */
export function Preview({
  name,
  path,
  size: known,
  href,
  image,
  preview,
  onClose,
}: {
  name: string
  path: string
  /** The size before the preview comes. */
  size?: number
  href: string
  /** Where to show the file from when the preview says it is an image. */
  image?: string
  preview: UseQueryResult<PreviewData>
  onClose: () => void
}) {
  const t = useT()
  const size = useSize()
  const bytes = known ?? preview.data?.size
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent variant="panel">
        <DialogBar title={name} mono />
        <div className="min-h-0 flex-1 overflow-y-auto px-6 py-4">
          <PreviewBody name={name} image={image} preview={preview} />
        </div>
        <div className="flex flex-wrap items-center gap-3 border-t px-6 py-2.5">
          <span className="truncate font-mono type-meta text-muted-foreground" translate="no">
            {path}
          </span>
          {bytes === undefined ? null : (
            <span className="type-meta text-muted-foreground tabular-nums">{size(bytes)}</span>
          )}
          <Button
            variant="outline"
            size="sm"
            className="ml-auto"
            render={<a href={href} download={name} />}
          >
            <DownloadSimpleIcon aria-hidden="true" data-icon="inline-start" />
            {t("files.download")}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  )
}

/** A file's text or image, or why it is not shown. */
export function PreviewBody({
  name,
  image,
  preview,
}: {
  name: string
  image?: string
  preview: UseQueryResult<PreviewData>
}) {
  const t = useT()
  const size = useSize()
  if (preview.isPending) return <LoadingRows label={t("files.loading")} />
  if (preview.isError) return <Problem error={preview.error} />
  const data = preview.data
  if (image && data.image)
    return (
      <img src={image} alt={name} className="mx-auto max-h-full max-w-full rounded-lg border" />
    )
  if (data.tooLarge)
    return <p className="text-sm text-muted-foreground">{t("files.tooLarge", size(data.size))}</p>
  if (data.text === undefined || data.text === null)
    return <p className="text-sm text-muted-foreground">{t("files.binary")}</p>
  return (
    <pre
      className="overflow-x-auto rounded-xl border bg-muted/30 p-3 font-mono text-xs leading-5"
      translate="no"
    >
      {data.text}
    </pre>
  )
}

/** A name is one path segment: not empty, `.` or `..`, and without `/` or NUL. */
const validName = (name: string) =>
  name !== "" && name !== "." && name !== ".." && !name.includes("/") && !name.includes("\0")

/** The line that says which folder a dialog acts in. */
export function Where({ folder }: { folder: string }) {
  const t = useT()
  return (
    <p className="text-muted-foreground">
      {t("files.in")}{" "}
      <span className="font-mono" translate="no">
        {folder}
      </span>
    </p>
  )
}

/** Asks for a name, for a new folder or a rename, then runs `onSave` with it and `refresh`. */
export function NameDialog({
  title,
  action,
  label,
  initial = "",
  folder,
  refresh,
  onSave,
  onClose,
  children,
}: {
  title: string
  action: string
  label: string
  /** The name now; the same name cannot be saved. */
  initial?: string
  folder: string
  refresh: () => Promise<unknown>
  onSave: (name: string) => Promise<unknown>
  onClose: () => void
  children?: ReactNode
}) {
  const [name, setName] = useState(initial)
  const { busy, problem, run } = useWrite(refresh, onClose)
  return (
    <Confirm
      title={title}
      action={action}
      busy={busy}
      ready={validName(name) && name !== initial}
      problem={problem}
      onClose={onClose}
      onConfirm={() => void run(() => onSave(name))}
    >
      <FormField label={label}>
        <Input
          value={name}
          onChange={(event) => setName(event.target.value)}
          autoFocus
          spellCheck={false}
        />
      </FormField>
      <Where folder={folder} />
      {children}
    </Confirm>
  )
}

/** Asks to upload the chosen files, then sends them one at a time with `send` and runs `refresh`. */
export function UploadDialog({
  chosen,
  existing,
  where,
  blocked = false,
  send,
  refresh,
  onClose,
  onProgress,
  children,
}: {
  chosen: File[]
  /** The names in the folder now. */
  existing: Set<string>
  where: ReactNode
  /** The files cannot go, and `children` says why. */
  blocked?: boolean
  send: (file: File, onProgress: (done: number) => void) => Promise<unknown>
  refresh: () => Promise<unknown>
  onClose: () => void
  onProgress: (uploads: Upload[]) => void
  children?: ReactNode
}) {
  const t = useT()
  const start = async () => {
    onClose()
    await sendAll(chosen, send, onProgress)
    await refresh()
  }
  return (
    <Confirm
      title={t("files.uploadTitle", chosen.length)}
      action={t("files.upload")}
      busy={blocked}
      onClose={onClose}
      onConfirm={() => void start()}
    >
      {where}
      <ChosenFiles chosen={chosen} existing={existing} />
      {children}
    </Confirm>
  )
}
