import { useQuery } from "@tanstack/react-query"
import { useBlocker } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import { toast } from "sonner"

import { toProblem, type Problem as ProblemBody, type Schemas } from "@/api/client"
import { previewQuery, refreshFiles, type Place } from "@/api/files"
import { queryClient } from "@/api/queries"
import { useDataObject } from "@/components/data-object"
import { useSize, WriteButton } from "@/components/file-manager"
import { useGate, useGateReason, useHereGate } from "@/components/gate"
import { LeaveDialog } from "@/components/leave-dialog"
import { LoadingRows } from "@/components/page"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { FileBar, GoTo } from "@/routes/service/file-bar"
import { FileCard, FileNote, Say } from "@/routes/service/file-card"
import { send } from "@/routes/service/file-dialogs"
import {
  contentUrl,
  keyOf,
  mountOf,
  nameOf,
  savable,
  sourceOf,
  toLineFeeds,
  withLineEndsOf,
  type Files,
  type Mount,
  type Source,
} from "@/routes/service/file-paths"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

interface ViewProps {
  place: Place
  files: Files
  path: string
  whose: ReactNode
  onOpen: (path: string) => void
  onEdit: (source: Source) => void
}

/** One file, read and edited where the list was. */
export function FileView(props: ViewProps) {
  const mount = mountOf(props.files.mounts, props.path)
  const source = sourceOf(mount)
  return mount && source ? (
    <KeyFile {...props} mount={mount} source={source} />
  ) : (
    <PlainFile {...props} mount={mount} />
  )
}

/** The text being typed, and the file's text when the editor opened; nothing while the file is only
 * shown. */
function useTyped() {
  const [typed, setTyped] = useState<{ original: string; text: string }>()
  return {
    original: typed?.original,
    text: typed?.text,
    changed: typed !== undefined && typed.text !== toLineFeeds(typed.original),
    open: (original: string) => setTyped({ original, text: toLineFeeds(original) }),
    type: (text: string) => setTyped((was) => (was ? { ...was, text } : was)),
    close: () => setTyped(undefined),
  }
}

/** The card both kinds of file share: the path, the actions, and the text or its editor. */
function Shown({
  files,
  path,
  whose,
  mount,
  typed,
  save,
  problem,
  dialog,
  actions,
  onOpen,
  children,
}: Pick<ViewProps, "files" | "path" | "whose" | "onOpen"> & {
  mount?: Mount
  typed: ReturnType<typeof useTyped>
  save: { label: string; busy?: boolean; run: (text: string) => void }
  problem?: ReactNode
  /** The review of what was typed. */
  dialog?: ReactNode
  actions: ReactNode
  children: ReactNode
}) {
  const t = useT()
  const { text, changed } = typed
  const leaving = useBlocker({
    shouldBlockFn: () => changed,
    enableBeforeUnload: () => changed,
    withResolver: true,
  })
  return (
    <>
      <FileCard>
        <FileBar whose={whose} path={path} onOpen={onOpen}>
          {text === undefined ? (
            <>
              <GoTo files={files} onOpen={onOpen} />
              {actions}
            </>
          ) : (
            <>
              <Button variant="ghost" size="sm" disabled={save.busy} onClick={typed.close}>
                {t("plan.cancel")}
              </Button>
              <Button size="sm" disabled={!changed || save.busy} onClick={() => save.run(text)}>
                {save.label}
              </Button>
            </>
          )}
        </FileBar>
        {text === undefined ? null : problem}
        {text === undefined ? (
          children
        ) : (
          <div className="p-3">
            <Textarea
              mono
              autoFocus
              className="min-h-80"
              aria-label={t("files.contents", nameOf(path))}
              value={text}
              disabled={save.busy}
              onChange={(event) => typed.type(event.target.value)}
            />
          </div>
        )}
      </FileCard>
      <FileNote mount={mount} />
      {dialog}
      {leaving.status === "blocked" ? (
        <LeaveDialog onStay={leaving.reset} onLeave={leaving.proceed}>
          {t("files.leaveBody", nameOf(path))}
        </LeaveDialog>
      ) : null}
    </>
  )
}

function Download({ place, path }: { place: Place; path: string }) {
  const t = useT()
  return (
    <Button
      variant="outline"
      size="sm"
      render={<a href={contentUrl(place, path)} download={nameOf(path)} />}
    >
      {t("files.download")}
    </Button>
  )
}

type SaveProblem = ProblemBody | "changed"

/** Writes the typed text over the file, unless the file is no longer the one that was opened. */
function useSaveFile(place: Place, path: string, original: string, onSaved: () => void) {
  const t = useT()
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState<SaveProblem>()
  const run = async (text: string) => {
    setBusy(true)
    setProblem(undefined)
    try {
      const now = await queryClient.query(previewQuery(place, path))
      if (now.text !== original) {
        setProblem("changed")
        return
      }
      const file = new File([withLineEndsOf(original, text)], nameOf(path))
      await send(place, now.path, file, true, () => undefined)
      onSaved()
      toast.success(t("files.saved", nameOf(path)))
      await refreshFiles(place.project, place.pod)
    } catch (error) {
      setProblem(toProblem(error))
    } finally {
      setBusy(false)
    }
  }
  return { busy, problem, run }
}

function SaveFailed({ problem }: { problem?: SaveProblem }) {
  const t = useT()
  if (!problem) return null
  return (
    <div className="p-4">
      {problem === "changed" ? (
        <p role="alert" className="type-body text-warn-strong">
          {t("files.changedMeanwhile")}
        </p>
      ) : (
        <Problem problem={problem} />
      )}
    </div>
  )
}

/** A file of the image or of a volume: saving writes it in this replica. */
function PlainFile({ place, files, path, whose, mount, onOpen }: ViewProps & { mount?: Mount }) {
  const t = useT()
  const preview = useQuery(previewQuery(place, path))
  const original = preview.data?.text ?? undefined
  const typed = useTyped()
  const save = useSaveFile(place, path, typed.original ?? "", typed.close)
  const why = useGateReason()(useHereGate("openTerminal"))
  // A link may lead to a file of another mount.
  const holder = preview.data ? mountOf(files.mounts, preview.data.path) : mount
  const edit = savable(holder) ? original : undefined
  return (
    <Shown
      files={files}
      path={path}
      whose={whose}
      mount={holder}
      typed={typed}
      save={{ label: t("draft.save"), busy: save.busy, run: (text) => void save.run(text) }}
      problem={<SaveFailed problem={save.problem} />}
      actions={
        <>
          <EditFile text={edit} why={why} onOpen={typed.open} />
          {preview.isError ? null : <Download place={place} path={path} />}
        </>
      }
      onOpen={onOpen}
    >
      <Contents reading={preview.isPending} error={preview.error} text={original}>
        <NoText data={preview.data} />
      </Contents>
    </Shown>
  )
}

/** Opens a file's text to be edited; nothing when it has none, or may not be written. */
function EditFile({
  text,
  why,
  onOpen,
}: {
  text?: string
  why?: string
  onOpen: (text: string) => void
}) {
  const t = useT()
  if (text === undefined) return null
  return <WriteButton why={why} label={t("files.editFile")} onClick={() => onOpen(text)} />
}

function NoText({ data }: { data?: Schemas.FilePreview }) {
  const t = useT()
  const size = useSize()
  return data?.tooLarge ? t("files.tooLarge", size(data.size)) : t("files.binary")
}

/** A file's text; `children` says why there is none. */
function Contents({
  reading,
  error,
  text,
  children,
}: {
  reading: boolean
  error: unknown
  text?: string
  children: ReactNode
}) {
  const t = useT()
  if (reading || error)
    return (
      <div className="p-4">
        {reading ? <LoadingRows label={t("files.loading")} /> : <Problem error={error} />}
      </div>
    )
  if (text === undefined) return <Say>{children}</Say>
  return (
    <pre className="overflow-x-auto p-4 type-mono text-main" translate="no">
      {text}
    </pre>
  )
}

function Reveal({
  visible,
  onVisible,
}: {
  visible: boolean
  onVisible: (visible: boolean) => void
}) {
  const t = useT()
  return (
    <Button variant="outline" size="sm" onClick={() => onVisible(!visible)}>
      {t(visible ? "files.hideContents" : "files.showContents")}
    </Button>
  )
}

/** Why the person cannot change the object, in a sentence. */
function useWhyNot(project: string, source: Source, managed?: string) {
  const t = useT()
  const gate = useGate(project, source.kind === "Secret" ? "changeSecrets" : "changeConfig")
  const reason = useGateReason()(gate)
  return managed ? t("ops.managedEdit", managed) : reason
}

const valueAt = (values: Record<string, string>, key: string | undefined) =>
  Object.entries(values).find(([name]) => name === key)?.[1]

/** A file made of a ConfigMap's or Secret's key: saving is a reviewed change of the object. */
function KeyFile({
  place,
  files,
  path,
  whose,
  mount,
  source,
  onOpen,
  onEdit,
}: ViewProps & { mount: Mount; source: Source }) {
  const t = useT()
  const secret = source.kind === "Secret"
  const [visible, setVisible] = useState(!secret)
  const data = useDataObject(place.project, source.kind, source.name, { enabled: visible })
  const key = keyOf(mount, path)
  const original = valueAt(data.values, key)
  const unreadable = visible && !data.pending && original === undefined
  const typed = useTyped()
  const { plan, dialog } = usePlanner(place.project, typed.close, true)
  const why = useWhyNot(place.project, source, data.managed)
  const save = (text: string) => {
    if (key === undefined) return
    const value = withLineEndsOf(typed.original ?? "", text)
    void plan({
      title: t("title.data", kindName(t, source.kind), source.name),
      changes: [
        {
          op: "data",
          kind: source.kind,
          name: source.name,
          changes: [{ key, op: "set", value }],
        },
      ],
    })
  }
  return (
    <Shown
      files={files}
      path={path}
      whose={whose}
      mount={mount}
      typed={typed}
      save={{ label: t("edit.review"), run: save }}
      dialog={dialog}
      actions={
        <>
          {secret ? <Reveal visible={visible} onVisible={setVisible} /> : null}
          <EditFile text={original} why={why} onOpen={typed.open} />
          {unreadable ? (
            <Button variant="outline" size="sm" onClick={() => onEdit(source)}>
              {t("files.edit", source.name)}
            </Button>
          ) : null}
          {secret ? null : <Download place={place} path={path} />}
        </>
      }
      onOpen={onOpen}
    >
      {visible ? (
        <Contents reading={data.pending} error={data.error} text={original}>
          {t("files.keyElsewhere", source.name)}
        </Contents>
      ) : (
        <Say>{t("files.contentsHidden")}</Say>
      )}
    </Shown>
  )
}
