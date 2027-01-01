// The YAML of one object, beside the others of the same service. What is wrong shows while the
// person types, at its line and at the bottom; one review applies every object that was changed.
import { useQuery, type UseQueryResult } from "@tanstack/react-query"
import { useNavigate } from "@tanstack/react-router"
import { lazy, Suspense, useMemo, useRef } from "react"

import { isUnread, type Schemas } from "@/api/client"
import { kindSchemaQuery, objectQuery, type ObjectAddress } from "@/api/queries/objects"
import { projectQuery } from "@/api/queries/projects"
import type { Gate } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { RefusedSome } from "@/components/refused"
import type { LineMark, YamlEditorHandle } from "@/components/yaml-editor"
import { useT, type Translate } from "@/i18n"
import { objectKey as keyOfAddress, refId, type Ref } from "@/lib/objects"
import { objectLink } from "@/lib/place"
import type { KindSchema } from "@/model/kind-schema"
import type { ObjectEdit } from "@/model/object-edits"
import { keyOf, type Placed, type Placement } from "@/model/object-map"
import type { Route } from "@/model/service"
import { isYamlWarning, type YamlProblem } from "@/model/yaml-check"
import { ObjectMenu, readOnlyResources, useObjectGates } from "@/routes/objects/actions"
import { Back } from "@/routes/objects/back"
import { Beside } from "@/routes/objects/beside"
import { EditBar } from "@/routes/objects/edit-bar"
import type { ObjectEdits, RefusedEdit } from "@/routes/objects/edits"
import { Notices, ReadOnly } from "@/routes/objects/notices"
import { PodSelect } from "@/routes/objects/pod-select"
import { Relation } from "@/routes/objects/relation"
import type { Root, Roots } from "@/routes/objects/roots"
import {
  label,
  objectWords,
  problemWords,
  typeName,
  type ObjectWords,
} from "@/routes/objects/words"
import { Button } from "@zeabur-oss/design-system/components/button"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

const YamlEditor = lazy(() =>
  import("@/components/yaml-editor").then((m) => ({ default: m.YamlEditor })),
)

interface Shown {
  project: string
  objectKey: string
  address: ObjectAddress
  placement?: Placement
  /** What the object belongs to. */
  root?: Ref
  roots: Roots
  edits: ObjectEdits
}

type Asked = Omit<Shown, "objectKey">

/** The object, under the one key of its edit: a link may name the kind in place of the plural. */
function useShown(asked: Asked) {
  const { project, address, placement } = asked
  const object = useQuery(objectQuery(project, address, { poll: true }))
  const gates = useObjectGates(project, object.data)
  const resource = object.data?.resource ?? address.resource
  const objectKey = keyOfAddress({ ...address, resource })
  const placed = placement?.objects.find((o) => keyOf(o) === objectKey)
  return {
    shown: { ...asked, address: { ...address, resource }, objectKey },
    object,
    gates,
    placed,
    editable: gates.edit.open && isEditable(object, placed),
  }
}

function Title({ project, known }: { project: string; known?: Root }) {
  const t = useT()
  return (
    <div className="flex flex-col gap-1 md:mb-3 md:gap-3">
      <Back link={known?.link ?? { to: "/projects/$project/objects", params: { project } }}>
        {known?.title ?? t("objects.back")}
      </Back>
      <PageHeader title={t("project.entry.objects")} />
    </div>
  )
}

export function ObjectEditor(asked: Asked) {
  const { project, root, roots, edits } = asked
  const { shown, object, gates, placed, editable } = useShown(asked)
  const { objectKey, placement, address } = shown
  const routes = useQuery(projectQuery(project)).data?.routes
  const t = useT()
  const navigate = useNavigate()
  const editor = useRef<YamlEditorHandle | undefined>(undefined)
  /** The line to show once the editor of another object is there. */
  const wanted = useRef<{ object: string; line: number } | undefined>(undefined)
  const goTo = (to: string, line: number) => {
    if (to === objectKey) return editor.current?.jump(line)
    wanted.current = { object: to, line }
    void navigate(objectLink(project, to, root))
  }
  const known = root && roots.get(refId(root))
  const onEditor = (handle: YamlEditorHandle) => {
    editor.current = handle
    if (wanted.current?.object === objectKey) handle.jump(wanted.current.line)
    wanted.current = undefined
  }
  return (
    <PageColumn gap="sm" className="my-3 min-h-0 flex-1 md:my-6">
      <Title project={project} known={known} />
      {placement ? <RefusedSome errors={placement.errors} /> : null}
      <div className="flex min-h-0 flex-1 flex-col overflow-clip rounded-lg border bg-card has-[.cm-focused]:border-ring sm:flex-row">
        {root && placement ? (
          <Beside
            project={project}
            root={root}
            known={known}
            routes={routes}
            placement={placement}
            current={podIn(known, address) ?? objectKey}
            edits={edits}
          />
        ) : null}
        <section className="flex min-h-0 min-w-0 flex-1 flex-col">
          {object.isPending ? (
            <LoadingRows label={t("common.loading")} rows={6} />
          ) : isUnread(object) ? (
            <div className="flex-1 overflow-auto p-4">
              <Problem error={object.error} />
            </div>
          ) : (
            <Yaml
              shown={shown}
              known={known}
              placed={placed}
              object={object.data}
              routes={routes}
              editable={editable}
              deleteGate={gates.delete}
              onEditor={onEditor}
            />
          )}
          <Footer
            shown={shown}
            placed={placed}
            editable={editable}
            object={object}
            gate={gates.edit}
            editor={editor}
            goTo={goTo}
          />
        </section>
      </div>
    </PageColumn>
  )
}

function Footer({
  shown,
  placed,
  editable,
  object,
  gate,
  editor,
  goTo,
}: {
  shown: Shown
  placed?: Placed
  editable: boolean
  object: UseQueryResult<Schemas.ObjectDocument>
  gate: Gate
  editor: React.RefObject<YamlEditorHandle | undefined>
  goTo: (key: string, line: number) => void
}) {
  const { objectKey, placement, root, edits } = shown
  return (
    <footer className="flex min-h-11 shrink-0 flex-wrap items-center gap-x-3 gap-y-2 border-t px-3 py-1.5 text-xs text-secondary md:px-4">
      {object.data && !editable ? (
        <ReadOnly {...shown} placed={placed} object={object.data} gate={gate} />
      ) : null}
      {!editable && !object.isPending ? <DiscardOne edits={edits} objectKey={objectKey} /> : null}
      {edits.list.length ? (
        <EditBar edits={edits} objectKey={objectKey} editor={editor} onGoTo={goTo} />
      ) : editable && placement && object.data ? (
        <Relation
          placement={placement}
          of={{
            group: shown.address.group,
            kind: object.data.origin.kind,
            name: shown.address.name,
          }}
          root={root}
        />
      ) : null}
    </footer>
  )
}

/** A tool or a controller would write the object back. */
function isEditable(object: UseQueryResult<Schemas.ObjectDocument>, placed: Placed | undefined) {
  if (isUnread(object) || !object.data) return false
  const { provenance, resource } = object.data
  return !provenance.tool && !placed?.madeBy && !readOnlyResources.has(resource)
}

/** For an edit that can't be saved any more, since its object is gone or read-only now. The bar
 * discards all of them. */
function DiscardOne({ edits, objectKey }: { edits: ObjectEdits; objectKey: string }) {
  const t = useT()
  const edit = edits.edits[objectKey]
  if (!edit || edits.list.length === 1) return null
  return (
    <Button
      variant="outline"
      size="sm"
      className="self-start"
      onClick={() => edits.drop(objectKey)}
    >
      {t("objects.discardOne")}
    </Button>
  )
}

/** The list has one entry for all replicas, which stands for the one that is open. */
const podIn = (root: Root | undefined, { resource, name }: ObjectAddress) =>
  resource === "pods" && root?.pods.includes(name) ? `core/v1/pods/${root.pods[0]}` : undefined

function wordsOf(
  t: Translate,
  {
    placement,
    placed,
    address,
    rootName,
    object,
    routes,
  }: {
    placement?: Placement
    placed?: Placed
    address: ObjectAddress
    rootName?: string
    routes?: Route[]
    object?: Schemas.ObjectDocument
  },
): ObjectWords {
  if (address.resource === "pods" && address.group === "")
    return { title: t("objects.replica"), why: rootName ? t("objects.partOf", rootName) : "" }
  if (placement && placed) return objectWords(t, placement, placed, rootName, routes)
  return { title: object?.origin.kind ?? address.name, why: "" }
}

function marksOf(
  t: Translate,
  problems: readonly YamlProblem[],
  refused: RefusedEdit | undefined,
): LineMark[] {
  const marks = problems.map((problem): LineMark => ({
    line: problem.line,
    from: problem.from,
    to: problem.to,
    tone: isYamlWarning(problem) ? "warn" : "fail",
    message: problemWords(t, problem).is,
  }))
  return refused
    ? [{ line: refused.line, tone: "fail", message: t("yaml.refused") }, ...marks]
    : marks
}

const none: YamlProblem[] = []
function useMarks(edits: ObjectEdits, objectKey: string) {
  const t = useT()
  const problems = edits.problems[objectKey] ?? none
  const refused = edits.refused?.key === objectKey ? edits.refused : undefined
  return useMemo(() => marksOf(t, problems, refused), [t, problems, refused])
}

const apiVersionOf = ({ group, version }: ObjectAddress) =>
  group ? `${group}/${version}` : version

function YamlHeader({
  shown,
  known,
  object,
  words,
  deleteGate,
}: {
  shown: Shown
  known?: Root
  object: Schemas.ObjectDocument
  words: ObjectWords
  deleteGate: Gate
}) {
  const { project, address, root, edits, objectKey } = shown
  const ref = object.origin
  return (
    <header className="flex items-center gap-3 border-b px-3 py-2 md:px-4 md:py-3">
      <div className="min-w-0 flex-1">
        <h2 className="flex flex-wrap items-center gap-x-2.5 gap-y-1 text-sm font-semibold">
          {words.title}
          {known && address.resource === "pods" && known.pods.length > 1 ? (
            <PodSelect project={project} root={known} pod={address.name} />
          ) : (
            <code
              className="truncate font-mono text-xs font-normal text-secondary"
              title={label(ref)}
              translate="no"
            >
              {label(ref)}
            </code>
          )}
        </h2>
        {words.why ? (
          <p className="mt-1 text-xs wrap-anywhere text-secondary">{words.why}</p>
        ) : null}
      </div>
      <ObjectMenu
        project={project}
        address={address}
        object={object}
        root={root}
        deleteGate={deleteGate}
        onDeleted={() => edits.drop(objectKey)}
      />
    </header>
  )
}

function Yaml({
  shown,
  known,
  placed,
  object,
  editable,
  deleteGate,
  routes,
  onEditor,
}: {
  shown: Shown
  known?: Root
  placed?: Placed
  object: Schemas.ObjectDocument
  editable: boolean
  deleteGate: Gate
  routes?: Route[]
  onEditor: (handle: YamlEditorHandle) => void
}) {
  const t = useT()
  const { project, objectKey, address, placement, root, roots, edits } = shown
  const words = wordsOf(t, {
    placement,
    placed,
    address,
    rootName: known?.title ?? root?.name,
    object,
    routes,
  })
  const { kind } = object.origin
  const apiVersion = apiVersionOf(address)
  const schema = useQuery({ ...kindSchemaQuery(apiVersion, kind), enabled: editable })
  const edit = edits.edits[objectKey]
  const base = edit?.base ?? object.yaml
  const ref = { group: address.group, kind, name: address.name }
  const marks = useMarks(edits, objectKey)
  const editOf = (text: string): ObjectEdit => ({
    key: objectKey,
    address: { ...address, resource: object.resource },
    apiVersion,
    ref,
    base,
    text,
  })
  return (
    <>
      <YamlHeader
        shown={shown}
        known={known}
        object={object}
        words={words}
        deleteGate={deleteGate}
      />
      <Notices
        project={project}
        object={object}
        address={address}
        placed={placed}
        placement={placement}
        root={root}
        roots={roots}
        editable={editable}
        unchecked={editable && schema.isError}
      />
      <Suspense fallback={<Skeleton variant="card" className="min-h-0 flex-1" />}>
        <YamlEditor
          key={`${objectKey} ${edits.generation} ${editable} ${base}`}
          initial={edit?.text ?? base}
          label={t("yaml.label", label(ref))}
          size="card"
          readOnly={!editable}
          marks={marks}
          assist={{
            schema: schema.data as KindSchema | undefined,
            names: edits.names,
            typeName: (type) => typeName(t, type),
          }}
          onChange={(text) => edits.change(editOf(text))}
          onPause={(text) => edits.settle(editOf(text))}
          onReady={onEditor}
        />
      </Suspense>
    </>
  )
}
