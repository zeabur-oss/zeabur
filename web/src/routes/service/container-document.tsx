import { createContext, lazy, Suspense, use, useState } from "react"
import EyeIcon from "~icons/ph/eye"
import EyeSlashIcon from "~icons/ph/eye-slash"
import FileIcon from "~icons/ph/file"
import LockIcon from "~icons/ph/file-lock"

import { useDataObject } from "@/components/data-object"
import { Nothing } from "@/components/files/contents"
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
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { nameOf } from "@/lib/paths"
import { keyOf, mountOf, sourceOf, type Mount, type Source } from "@/routes/service/file-paths"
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
export const ContainerFiles = createContext<{ project: string; mounts: Mount[] }>({
  project: "",
  mounts: [],
})

/** A file of a volume or the image, or one made of a ConfigMap's or Secret's key. */
export function ContainerDocument(props: DocumentProps) {
  const { project, mounts } = use(ContainerFiles)
  const mount = mountOf(mounts, props.path)
  const object = sourceOf(mount)
  return mount && object ? (
    <KeyDocument {...props} project={project} mount={mount} object={object} />
  ) : (
    <PlainDocument {...props} />
  )
}

const valueAt = (values: Record<string, string>, key: string | undefined) =>
  Object.entries(values).find(([name]) => name === key)?.[1]

/** Saving is a reviewed change of the object. */
function KeyDocument({
  source,
  path,
  tools,
  project,
  mount,
  object,
}: DocumentProps & { project: string; mount: Mount; object: Source }) {
  const t = useT()
  const { kind, name } = object
  const secret = kind === "Secret"
  const [visible, setVisible] = useState(!secret)
  const [editing, setEditing] = useState(false)
  const data = useDataObject(project, kind, name, { enabled: visible })
  const key = keyOf(mount, path)
  const value = visible ? valueAt(data.values, key) : undefined
  const draft = useDraft()
  const { plan, dialog } = usePlanner(project, draft.drop, true)
  const gate = useGate(project, secret ? "changeSecrets" : "changeConfig")
  const denied = useGateReason()(gate)
  const why = data.managed ? t("ops.managedEdit", data.managed) : denied
  const href = source.download({ path, name: nameOf(path), folder: false, opens: true })
  const save = (original: string, text: string) => {
    if (key === undefined) return
    void plan({
      title: t("title.data", kindName(t, kind), name),
      changes: [
        {
          op: "data",
          kind,
          name,
          changes: [{ key, op: "set", value: withLineEndsOf(original, text) }],
        },
      ],
    })
  }
  const contents = () => {
    if (!visible)
      return (
        <Nothing
          icon={LockIcon}
          title={t("files.contentsHidden")}
          action={
            <Button variant="secondary" size="sm" onClick={() => setVisible(true)}>
              <EyeIcon aria-hidden="true" />
              {t("files.showContents")}
            </Button>
          }
        />
      )
    if (value !== undefined)
      return <DocumentText path={path} text={value} readOnly={why !== undefined} draft={draft} />
    if (data.pending || data.error)
      return (
        <div className="p-4">
          {data.error ? <Problem error={data.error} /> : <LoadingRows label={t("files.loading")} />}
        </div>
      )
    return (
      <Nothing
        icon={FileIcon}
        title={t("files.keyElsewhere", name)}
        action={
          <Button variant="secondary" size="sm" onClick={() => setEditing(true)}>
            {t("files.edit", name)}
          </Button>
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
        save={{ label: t("edit.review"), busy: false, run: save }}
        notice={
          value !== undefined && why ? <p className="text-sm text-secondary">{why}</p> : undefined
        }
        actions={
          <>
            {secret ? (
              <Tool
                label={t(visible ? "files.hideContents" : "files.showContents")}
                icon={visible ? EyeSlashIcon : EyeIcon}
                onClick={() => setVisible(!visible)}
              />
            ) : null}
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
