import { useState } from "react"
import type { Schemas } from "@/api/client"
import { nameOf, join } from "@/api/paths"
import { usePlanner } from "@/components/plan/planner"
import type { FileSource } from "@/components/files/source"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import type { Service } from "@/model/service"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogDescription,
  DialogBody,
  DialogFooter,
} from "@zeabur-oss/design-system/components/dialog"
import { Input } from "@zeabur-oss/design-system/components/input"
import { MenuItem, MenuSeparator } from "@zeabur-oss/design-system/components/menu"
import { SplitButton } from "@zeabur-oss/design-system/components/split-button"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

export function SaveFile({
  busy,
  keep,
  once,
}: {
  busy: boolean
  keep: (secret: boolean) => void
  once?: () => void
}) {
  const t = useT()
  return (
    <SplitButton
      label={t("files.keep")}
      description={t("files.keepHint")}
      menuLabel={t("files.moreSaves")}
      size="sm"
      disabled={busy}
      onClick={() => keep(false)}
    >
      <MenuItem description={t("files.secretHint")} onClick={() => keep(true)}>
        {t("files.saveSecret")}
      </MenuItem>
      {once ? (
        <>
          <MenuSeparator />
          <MenuItem description={t("files.onceHint")} onClick={once}>
            {t("files.once")}
          </MenuItem>
        </>
      ) : null}
    </SplitButton>
  )
}

export function useKeeping(
  project: string,
  service: Service | undefined,
  container: string | undefined,
) {
  const t = useT()
  const { plan, dialog } = usePlanner(project, undefined, true)
  const [adding, setAdding] = useState<{
    folder: string
    source?: FileSource
    replaceSecret?: boolean
  }>()
  const current = service?.containers.find((c) => !c.init && c.name === container)
  if (!service || !container || !current || service.provenance.tool || service.kind === "Job")
    return undefined
  const workload = { kind: service.kind, name: service.name }
  const files = current.mounts.filter((m) => m.keptOriginal != null)
  const stop = (path: string) => {
    const file = files.find((m) => m.mountPath === path)
    if (!file) return undefined
    const restore = !!file.keptOriginal
    const label = t(restore ? "files.restore" : "files.delete")
    return {
      restore,
      label,
      run: () =>
        plan({
          title: label,
          changes: [{ op: "stopKeepingFile", workload, container, path }],
          summary: {
            action: label,
            lines: [t(restore ? "files.restoreReview" : "files.deleteReview", path)],
          },
        }),
    }
  }
  const keep = (
    path: string,
    content: Schemas.FileContent,
    secret: boolean,
    onApplied: () => void,
    unknown = false,
  ) => {
    plan(
      {
        title: t("files.keepTitle", path),
        changes: [{ op: "keepFile", workload, container, path, content, secret }],
        notes: [
          t("files.readOnlyReview"),
          ...(!secret ? [t("files.passwordReview")] : []),
          ...(unknown ? [t("files.unknownReview")] : []),
        ],
      },
      { onApplied },
    )
  }
  const close = () => setAdding(undefined)
  const replace = (path: string, secret: boolean) =>
    setAdding({ folder: path, replaceSecret: secret })
  const offline = (
    <>
      <Button size="sm" variant="secondary" onClick={() => setAdding({ folder: "/" })}>
        {t("files.newFile")}
      </Button>
      {files.map((m) => {
        const action = stop(m.mountPath)
        return (
          <div
            key={m.mountPath}
            className="flex max-w-full flex-wrap items-center justify-center gap-2"
          >
            <span className="wrap-anywhere type-mono">{m.mountPath}</span>
            <Button
              size="sm"
              variant="outline"
              onClick={() => replace(m.mountPath, m.kind === "Secret")}
            >
              {t("files.replace")}
            </Button>
            <Button size="sm" variant="outline" onClick={action?.run}>
              {action?.label}
            </Button>
          </div>
        )
      })}
    </>
  )
  return {
    files,
    replace,
    stop,
    keep,
    offline,
    add: (folder: string, source: FileSource) => setAdding({ folder, source }),
    dialogs: (
      <>
        {adding ? (
          <NewFile
            {...adding}
            close={close}
            keep={(path, content, secret) =>
              keep(
                path,
                content,
                secret,
                close,
                !adding.source && adding.replaceSecret === undefined,
              )
            }
          />
        ) : null}
        {dialog}
      </>
    ),
  }
}

export type Keeping = NonNullable<ReturnType<typeof useKeeping>>

async function contents(file: File): Promise<Schemas.FileContent> {
  const bytes = await file.arrayBuffer()
  try {
    const text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes)
    if (!text.includes("\0")) return { text }
  } catch {
    // Keep the bytes of a non-UTF-8 file.
  }
  return {
    base64: await new Promise<string>((resolve, reject) => {
      const reader = new FileReader()
      reader.onload = () => resolve(String(reader.result).split(",")[1] ?? "")
      reader.onerror = () => reject(reader.error)
      reader.readAsDataURL(file)
    }),
  }
}

interface NewFileProps {
  folder: string
  replaceSecret?: boolean
  source?: FileSource
  keep: (path: string, content: Schemas.FileContent, secret: boolean) => void
  close: () => void
}

function useNewFileSave(
  { source, keep, close }: NewFileProps,
  path: string,
  text: string,
  file?: File,
) {
  const t = useT()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>()
  const save = async (secret?: boolean) => {
    setBusy(true)
    setError(undefined)
    try {
      if (secret === undefined && source) {
        await source.write(path, file ?? new File([text], nameOf(path)), { replace: false })
        await source.refresh()
        close()
      } else {
        if ((file ?? new Blob([text])).size > 1024 * 1024)
          throw new Error(
            [t("sentence.files.file_too_large"), t("sentence.files.file_too_large.fix")].join(" "),
          )
        keep(path, file ? await contents(file) : { text }, !!secret)
      }
    } catch (e) {
      setError(e)
    } finally {
      setBusy(false)
    }
  }
  return { busy, error, save, clearError: () => setError(undefined) }
}

function NewFile(props: NewFileProps) {
  const { folder, replaceSecret, source, close } = props
  const t = useT()
  const replacing = replaceSecret !== undefined
  const [path, setPath] = useState(replacing ? folder : join(folder, ""))
  const [writing, setWriting] = useState(replacing)
  const [text, setText] = useState("")
  const [file, setFile] = useState<File>()
  const { busy, error, save, clearError } = useNewFileSave(props, path, text, file)
  function primaryAction() {
    if (replaceSecret !== undefined)
      return (
        <Button
          size="sm"
          disabled={busy || (!file && !text)}
          onClick={() => void save(replaceSecret)}
        >
          {t("edit.review")}
        </Button>
      )
    if (writing)
      return (
        <SaveFile
          busy={busy}
          keep={(secret) => void save(secret)}
          once={source ? () => void save() : undefined}
        />
      )
    return (
      <Button size="sm" disabled={!nameOf(path)} onClick={() => setWriting(true)}>
        {t("components.continue")}
      </Button>
    )
  }
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close()
      }}
    >
      <DialogContent>
        <DialogHeader closeLabel={t("common.close")}>
          <DialogTitle className="wrap-anywhere">{writing ? path : t("files.newFile")}</DialogTitle>
          <DialogDescription>
            {t(replacing ? "files.replaceForever" : "files.newHint")}
          </DialogDescription>
        </DialogHeader>
        <DialogBody>
          {writing ? (
            <div className="flex min-w-0 flex-col gap-3">
              <Textarea
                aria-label={t("files.contents", nameOf(path))}
                rows={8}
                value={text}
                disabled={!!file}
                onChange={(e) => setText(e.target.value)}
              />
              <label className="flex flex-col gap-1 text-sm">
                {t("files.fromComputer")}
                <Input type="file" onChange={(e) => setFile(e.target.files?.[0])} />
              </label>
            </div>
          ) : (
            <label className="flex flex-col gap-1 text-sm">
              {t("files.location")}
              <Input
                value={path}
                onChange={(e) => setPath(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && nameOf(path)) setWriting(true)
                }}
              />
            </label>
          )}
          {error ? <Problem error={error} /> : null}
        </DialogBody>
        <DialogFooter>
          {writing && !replacing ? (
            <Button
              variant="ghost"
              size="sm"
              onClick={() => {
                setWriting(false)
                setFile(undefined)
                clearError()
              }}
            >
              {t("plan.back")}
            </Button>
          ) : (
            <Button variant="ghost" size="sm" onClick={close}>
              {t("plan.cancel")}
            </Button>
          )}
          {primaryAction()}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
