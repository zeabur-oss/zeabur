import { useQuery } from "@tanstack/react-query"
import { useBlocker } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import { toast } from "sonner"

import { toProblem, type Problem as ProblemBody } from "@/api/client"
import { previewQuery, refreshFiles, type Place } from "@/api/files"
import { queryClient } from "@/api/queries"
import { useDataObject } from "@/components/data-object"
import { useSize, WriteButton } from "@/components/file-manager"
import { useGateReason, useGates, useHereGate } from "@/components/gate"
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

/** The text being typed; nothing while the file is only shown. */
function useTyped(original: string | undefined) {
  const [text, setText] = useState<string>()
  const changed = text !== undefined && text !== toLineFeeds(original ?? "")
  return { text, setText, changed }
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
  const { text, setText, changed } = typed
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
              <Button
                variant="ghost"
                size="sm"
                disabled={save.busy}
                onClick={() => setText(undefined)}
              >
                {t("plan.cancel")}
              </Button>
              <Button size="sm" disabled={!changed || save.busy} onClick={() => save.run(text)}>
                {save.label}
              </Button>
            </>
          )}
        </FileBar>
        {problem}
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
              onChange={(event) => setText(event.target.value)}
            />
          </div>
        )}
      </FileCard>
      {mount ? <FileNote mount={mount} /> : null}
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

function SaveFailed({ problem }: { problem: SaveProblem }) {
  const t = useT()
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
  const typed = useTyped(original)
  const save = useSaveFile(place, path, original ?? "", () => typed.setText(undefined))
  const why = useGateReason()(useHereGate("openTerminal"))
  // A link may lead to a file of another mount.
  const holder = preview.data ? mountOf(files.mounts, preview.data.path) : mount
  const editable = original !== undefined && holder?.readOnly === false
  return (
    <Shown
      files={files}
      path={path}
      whose={whose}
      mount={holder}
      typed={typed}
      save={{ label: t("draft.save"), busy: save.busy, run: (text) => void save.run(text) }}
      problem={
        save.problem && typed.text !== undefined ? <SaveFailed problem={save.problem} /> : undefined
      }
      actions={
        <>
          {editable ? (
            <WriteButton
              why={why}
              label={t("files.editFile")}
              onClick={() => typed.setText(toLineFeeds(original))}
            />
          ) : null}
          {preview.isError ? null : <Download place={place} path={path} />}
        </>
      }
      onOpen={onOpen}
    >
      <Contents reading={preview.isPending} error={preview.error} text={original}>
        {preview.data?.tooLarge ? <TooLarge bytes={preview.data.size} /> : t("files.binary")}
      </Contents>
    </Shown>
  )
}

function TooLarge({ bytes }: { bytes: number }) {
  const t = useT()
  const size = useSize()
  return t("files.tooLarge", size(bytes))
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
  const original = Object.hasOwn(data.values, key) ? data.values[key] : undefined
  const typed = useTyped(original)
  const { plan, dialog } = usePlanner(place.project, () => typed.setText(undefined), true)
  const gates = useGates(place.project)
  const reason = useGateReason()
  const gate = gates(secret ? "changeSecrets" : "changeConfig")
  const why = data.managed ? t("ops.managedEdit", data.managed) : reason(gate)
  const save = (text: string) =>
    void plan({
      title: t("title.data", kindName(t, source.kind), source.name),
      changes: [
        {
          op: "data",
          kind: source.kind,
          name: source.name,
          changes: [{ key, op: "set", value: withLineEndsOf(original ?? "", text) }],
        },
      ],
    })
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
          {secret ? (
            <Button variant="outline" size="sm" onClick={() => setVisible(!visible)}>
              {t(visible ? "files.hideContents" : "files.showContents")}
            </Button>
          ) : null}
          <EditKey
            text={original}
            why={why}
            source={source}
            ready={visible && !data.pending}
            onText={typed.setText}
            onObject={() => onEdit(source)}
          />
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

/** Edits a key's text here, and a key that is not text in the object's own editor. */
function EditKey({
  text,
  why,
  source,
  ready,
  onText,
  onObject,
}: {
  text?: string
  why?: string
  source: Source
  ready: boolean
  onText: (text: string) => void
  onObject: () => void
}) {
  const t = useT()
  if (text !== undefined)
    return (
      <WriteButton
        why={why}
        label={t("files.editFile")}
        onClick={() => onText(toLineFeeds(text))}
      />
    )
  if (!ready) return null
  return (
    <Button variant="outline" size="sm" onClick={onObject}>
      {t("files.edit", source.name)}
    </Button>
  )
}
