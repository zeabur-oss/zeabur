import { createContext, lazy, Suspense, use, useState } from "react"
import EyeIcon from "~icons/ph/eye"
import EyeSlashIcon from "~icons/ph/eye-slash"
import FileIcon from "~icons/ph/file"
import LockIcon from "~icons/ph/file-lock"

import { saveProblem, useDataObject } from "@/components/data-object"
import { EmptyPage } from "@/components/empty-page"
import {
  DocumentShell,
  DocumentText,
  DownloadTool,
  PlainDocument,
  useDraft,
} from "@/components/files/document"
import { withLineEndsOf } from "@/components/files/entries"
import type { DocumentProps } from "@/components/files/source"
import { Tool } from "@/components/files/toolbar"
import { useGate, useGateReason } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { SaveProblem } from "@/components/save-problem"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { nameOf } from "@/api/paths"
import { SaveFile, type Keeping } from "@/routes/service/kept-file"
import {
  canKeep,
  keyOf,
  mountOf,
  sourceOf,
  type Mount,
  type Source,
} from "@/routes/service/file-paths"
import { Button } from "@zeabur-oss/design-system/components/button"

const DataEditor = lazy(() =>
  import("@/components/data-editor").then((m) => ({ default: m.DataEditor })),
)

/** The editor of a ConfigMap or Secret, once one is chosen. */
export function SourceEditor({
  project,
  source,
  onClose,
}: {
  project: string
  source?: Source
  onClose: () => void
}) {
  if (!source) return null
  return (
    <Suspense fallback={null}>
      <DataEditor project={project} kind={source.kind} name={source.name} onClose={onClose} />
    </Suspense>
  )
}

/** The container whose files are open. */
export const ContainerFiles = createContext<{
  project: string
  mounts: Mount[]
  keeping?: Keeping
}>({
  project: "",
  mounts: [],
})

/** A file of a volume or the image, or one made of a ConfigMap's or Secret's key. */
export function ContainerDocument(props: DocumentProps) {
  const { project, mounts, keeping } = use(ContainerFiles)
  const mount = mountOf(mounts, props.path)
  const object = sourceOf(mount)
  return mount && object ? (
    <KeyDocument
      key={JSON.stringify([
        project,
        object.kind,
        object.name,
        props.path,
        keyOf(mount, props.path),
      ])}
      {...props}
      project={project}
      mount={mount}
      object={object}
    />
  ) : (
    <PlainDocument
      {...props}
      saveButton={
        keeping && canKeep(mount)
          ? (draft, busy, once) => (
              <SaveFile
                busy={busy}
                once={once}
                keep={(secret) => {
                  const { original, text } = draft
                  if (original === undefined || text === undefined) return
                  const file = withLineEndsOf(original, text)
                  keeping.keep(props.path, { text: file }, secret, () => draft.saved(text, file))
                }}
              />
            )
          : undefined
      }
    />
  )
}

function ShowTool({
  visible,
  onVisible,
}: {
  visible: boolean
  onVisible: (visible: boolean) => void
}) {
  const t = useT()
  return (
    <Tool
      label={t(visible ? "files.hideContents" : "files.showContents")}
      icon={visible ? EyeSlashIcon : EyeIcon}
      onClick={() => onVisible(!visible)}
    />
  )
}

function Hidden({ onShow }: { onShow: () => void }) {
  const t = useT()
  return (
    <EmptyPage framed icon={LockIcon} title={t("files.contentsHidden")}>
      <Button variant="outline" size="sm" onClick={onShow}>
        <EyeIcon aria-hidden="true" />
        {t("files.showContents")}
      </Button>
    </EmptyPage>
  )
}

/** The object is on its way, cannot be read, or does not hold the file as text. */
function NoValue({
  data: { pending, error },
  name,
  onEdit,
}: {
  data: Pick<ReturnType<typeof useDataObject>, "pending" | "error">
  name?: string
  onEdit: () => void
}) {
  const t = useT()
  if (pending || error)
    return (
      <div className="p-4">
        {error ? <Problem error={error} /> : <LoadingRows label={t("files.loading")} />}
      </div>
    )
  return (
    <EmptyPage
      framed
      icon={FileIcon}
      title={name ? t("files.keyElsewhere", name) : t("files.noPreview")}
    >
      <Button variant="outline" size="sm" onClick={onEdit}>
        {name ? t("files.edit", name) : t("files.replace")}
      </Button>
    </EmptyPage>
  )
}

/** The value behind the file, read once it may be seen, and why it may not be changed. */
function useKeyValue(
  project: string,
  { kind, name }: Source,
  key: string | undefined,
  visible: boolean,
) {
  const t = useT()
  const data = useDataObject(project, kind, name, { enabled: visible })
  const gate = useGate(project, kind === "Secret" ? "changeSecrets" : "changeConfig")
  const denied = useGateReason()(gate)
  return {
    data,
    value: visible ? Object.entries(data.values).find(([name]) => name === key)?.[1] : undefined,
    why: data.managed ? t("ops.managedEdit", data.managed) : denied,
  }
}

/** Whether the object was read without the key that the file is made of. */
const missing = (
  { values, binary, binaryKeys }: ReturnType<typeof useDataObject>,
  key: string | undefined,
) =>
  key !== undefined &&
  !Object.hasOwn(values, key) &&
  !Object.hasOwn(binary, key) &&
  !binaryKeys.includes(key)

/** The edit of one key, saved as a reviewed change of the object at the version it was read. */
function useKeyEdit(
  project: string,
  { kind, name }: Source,
  {
    path,
    keyName: key,
    kept,
    data,
    value,
    locked,
  }: {
    path: string
    keyName: string | undefined
    kept: boolean | undefined
    data: ReturnType<typeof useDataObject>
    value: string | undefined
    locked: boolean
  },
) {
  const t = useT()
  const { keeping } = use(ContainerFiles)
  const secret = kind === "Secret"
  const draft = useDraft()
  const { resourceVersion } = data
  const problem = missing(data, key)
    ? "unavailable"
    : (saveProblem(data) ?? (draft.stale(value, resourceVersion) ? "stale" : undefined))
  const readOnly = locked || problem !== undefined
  const disabled = readOnly || draft.behind(resourceVersion)
  const { plan, dialog } = usePlanner(project, undefined, true)
  const save = (original: string, text: string) => {
    if (key === undefined || !resourceVersion || disabled) return
    const file = withLineEndsOf(original, text)
    const onApplied = () => draft.saved(text, file, resourceVersion)
    if (kept && keeping) {
      keeping.keep(path, { text: file }, secret, onApplied, { resourceVersion })
      return
    }
    void plan(
      {
        title: t("title.data", kindName(t, kind), name),
        changes: [
          { op: "data", kind, name, resourceVersion, changes: [{ key, op: "set", value: file }] },
        ],
      },
      { onApplied },
    )
  }
  return { draft, problem, readOnly, disabled, save, dialog }
}

function KeyDocument({
  source,
  path,
  tools,
  project,
  mount,
  object,
}: DocumentProps & { project: string; mount: Mount; object: Source }) {
  const t = useT()
  const { keeping } = use(ContainerFiles)
  const { kind, name } = object
  const secret = kind === "Secret"
  const kept = keeping?.files.some((m) => m.mountPath === path && m.object?.name === name)
  const [visible, setVisible] = useState(!secret)
  const [editing, setEditing] = useState(false)
  const key = keyOf(mount, path)
  const { data, value, why } = useKeyValue(project, object, key, visible)
  const { draft, problem, readOnly, disabled, save, dialog } = useKeyEdit(project, object, {
    path,
    keyName: key,
    kept,
    data,
    value,
    locked: !visible || value === undefined || why !== undefined,
  })
  const href = source.download({ path, name: nameOf(path), folder: false, opens: true })
  const contents = () => {
    if (!visible) return <Hidden onShow={() => setVisible(true)} />
    if (problem === "unavailable" && !data.pending && !data.error)
      return <EmptyPage framed icon={FileIcon} title={t("data.unavailable")} />
    if (value !== undefined)
      return <DocumentText path={path} text={value} readOnly={readOnly} draft={draft} />
    return (
      <NoValue
        data={data}
        name={kept ? undefined : name}
        onEdit={() =>
          kept ? keeping?.replace(path, secret, data.resourceVersion) : setEditing(true)
        }
      />
    )
  }
  return (
    <>
      <DocumentShell
        path={path}
        tools={tools}
        draft={draft}
        save={{ label: t("edit.review"), busy: false, disabled, run: save }}
        notice={
          problem === "stale" ? (
            <SaveProblem problem={problem} data={data} />
          ) : value !== undefined && why ? (
            <p className="text-sm text-secondary">{why}</p>
          ) : undefined
        }
        actions={
          <>
            {secret ? <ShowTool visible={visible} onVisible={setVisible} /> : null}
            {href ? <DownloadTool href={href} name={nameOf(path)} /> : null}
          </>
        }
      >
        {contents()}
      </DocumentShell>
      {dialog}
      <SourceEditor
        project={project}
        source={editing ? object : undefined}
        onClose={() => setEditing(false)}
      />
    </>
  )
}
