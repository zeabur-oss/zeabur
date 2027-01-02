import { useRef, useState } from "react"
import { toast } from "sonner"
import { configMapsQuery, secretKeysQuery } from "@/api/queries/objects"
import { queryClient } from "@/api/query-client"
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
    resourceVersion?: string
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
    {
      added = false,
      unknown = false,
      resourceVersion,
    }: { added?: boolean; unknown?: boolean; resourceVersion?: string } = {},
  ) => {
    plan(
      {
        title: t("files.keepTitle", path),
        // The program can't write a kept file any more, and only this says so.
        details: !stop(path),
        changes: [{ op: "keepFile", workload, container, path, content, secret, resourceVersion }],
        notes: [
          t("files.readOnlyReview", stop(path)?.restore ?? !added),
          ...(!secret ? [t("files.passwordReview")] : []),
          ...(unknown ? [t("files.unknownReview")] : []),
        ],
      },
      { onApplied },
    )
  }
  const close = () => setAdding(undefined)
  const replace = async (path: string, secret: boolean, version?: string) => {
    const name = files.find((m) => m.mountPath === path)?.object?.name
    try {
      const resourceVersion =
        version ??
        (secret
          ? (await queryClient.query({ ...secretKeysQuery(project), staleTime: 0 })).items.find(
              (s) => s.name === name,
            )?.resourceVersion
          : (await queryClient.query({ ...configMapsQuery(project), staleTime: 0 })).items.find(
              (c) => c.origin.name === name,
            )?.origin.resourceVersion)
      if (resourceVersion) {
        setAdding({ folder: path, replaceSecret: secret, resourceVersion })
        return
      }
    } catch {
      // A replacement needs the version even when its contents stay hidden.
    }
    toast.error(t("data.unavailable"))
  }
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
              keep(path, content, secret, close, {
                added: true,
                resourceVersion: adding.resourceVersion,
                unknown: !adding.source && adding.replaceSecret === undefined,
              })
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

function Contents({
  name,
  text,
  onText,
  file,
  onFile,
}: {
  name: string
  text: string
  onText: (text: string) => void
  file?: File
  onFile: (file?: File) => void
}) {
  const t = useT()
  const input = useRef<HTMLInputElement>(null)
  return (
    <div className="flex min-w-0 flex-col gap-2">
      {file ? (
        <div className="flex min-w-0 items-center gap-2 text-sm">
          <span className="min-w-0 wrap-anywhere">{file.name}</span>
          <Button variant="ghost" size="sm" onClick={() => onFile(undefined)}>
            {t("files.unpick")}
          </Button>
        </div>
      ) : (
        <Textarea
          mono
          aria-label={t("files.contents", name)}
          rows={8}
          value={text}
          spellCheck={false}
          autoFocus
          onChange={(event) => onText(event.target.value)}
        />
      )}
      <input
        ref={input}
        type="file"
        hidden
        onChange={(event) => {
          onFile(event.target.files?.[0])
          event.target.value = ""
        }}
      />
      <Button
        variant="outline"
        size="sm"
        className="self-start"
        onClick={() => input.current?.click()}
      >
        {t("files.fromComputer")}
      </Button>
    </div>
  )
}

function PathField({
  value,
  onChange,
  onDone,
}: {
  value: string
  onChange: (path: string) => void
  onDone: () => void
}) {
  const t = useT()
  return (
    <label className="flex flex-col gap-1 text-sm">
      {t("files.location")}
      <Input
        value={value}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Enter" && nameOf(value)) onDone()
        }}
      />
    </label>
  )
}

function Hint({ replacing, writing }: { replacing: boolean; writing: boolean }) {
  const t = useT()
  if (replacing) return <DialogDescription>{t("files.replaceForever")}</DialogDescription>
  return writing ? null : <DialogDescription>{t("files.newHint")}</DialogDescription>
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
          {t("action.save")}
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
        {t("files.newFile.next")}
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
          <Hint replacing={replacing} writing={writing} />
        </DialogHeader>
        <DialogBody>
          {writing ? (
            <Contents
              name={nameOf(path)}
              text={text}
              onText={setText}
              file={file}
              onFile={setFile}
            />
          ) : (
            <PathField value={path} onChange={setPath} onDone={() => setWriting(true)} />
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
