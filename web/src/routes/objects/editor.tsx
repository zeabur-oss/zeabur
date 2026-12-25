// The YAML of one object, beside the others of the same service. What is wrong shows while the
// person types, at its line and at the bottom; one review applies every object that was changed.
import { useQuery, type UseQueryResult } from "@tanstack/react-query"
import { useNavigate } from "@tanstack/react-router"
import { lazy, Suspense, useMemo, useRef } from "react"

import { isUnread, type Schemas } from "@/api/client"
import { kindSchemaQuery, objectQuery, type ObjectAddress } from "@/api/queries"
import type { Gate } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import type { LineMark, YamlEditorHandle } from "@/components/yaml-editor"
import { useT, type Translate } from "@/i18n"
import { objectKey as keyOfAddress, refId, type Ref } from "@/lib/objects"
import { objectLink, objectsLink } from "@/lib/place"
import type { KindSchema } from "@/model/kind-schema"
import type { ObjectEdit } from "@/model/object-edits"
import { keyOf, listedOf, mapOf, type Box, type Placed, type Placement } from "@/model/object-map"
import { isWarning, type YamlProblem } from "@/model/yaml-check"
import { ObjectMenu, readOnlyResources, useObjectGates } from "@/routes/objects/actions"
import { Back } from "@/routes/objects/back"
import { Beside, EditBadge } from "@/routes/objects/beside"
import { boxView } from "@/routes/objects/box-words"
import { EditBar } from "@/routes/objects/edit-bar"
import type { ObjectEdits, RefusedEdit } from "@/routes/objects/edits"
import { Notices } from "@/routes/objects/notices"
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
import { Badge } from "@zeabur-oss/design-system/components/badge"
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
    shown: { ...asked, objectKey },
    object,
    gates,
    placed,
    editable: gates.edit.open && isEditable(object, placed),
  }
}

export function ObjectEditor(asked: Asked) {
  const { project, root, roots, edits } = asked
  const { shown, object, gates, placed, editable } = useShown(asked)
  const { objectKey } = shown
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
    <PageColumn gap="md" className="@container mt-4 mb-16 md:mt-6">
      <div className="flex flex-col gap-3">
        <Back
          link={
            root
              ? objectsLink(project, root)
              : { to: "/projects/$project/objects", params: { project } }
          }
        >
          {t("objects.back")}
        </Back>
        <Header
          shown={shown}
          placed={placed}
          rootName={known?.title ?? root?.name}
          object={object.data}
          deleteGate={gates.delete}
        />
      </div>
      <div className="flex flex-col gap-6 @3xl:flex-row @3xl:items-start">
        <Others shown={shown} known={known} />
        <div className="flex min-w-0 flex-1 flex-col gap-4">
          {object.isPending ? (
            <LoadingRows label={t("common.loading")} rows={10} />
          ) : isUnread(object) ? (
            <Problem error={object.error} />
          ) : (
            <Yaml
              shown={shown}
              known={known}
              placed={placed}
              object={object.data}
              editable={editable}
              gate={gates.edit}
              onEditor={onEditor}
            />
          )}
          {object.isPending || editable ? null : <DiscardOne edits={edits} objectKey={objectKey} />}
          <EditBar edits={edits} objectKey={objectKey} editor={editor} onGoTo={goTo} />
        </div>
      </div>
    </PageColumn>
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
      {t("objects.discardOne", label(edit.ref))}
    </Button>
  )
}

function Header({
  shown: { project, objectKey, address, placement, root, edits },
  placed,
  rootName,
  object,
  deleteGate,
}: {
  shown: Shown
  placed?: Placed
  rootName?: string
  object?: Schemas.ObjectDocument
  deleteGate: Gate
}) {
  const t = useT()
  const words = wordsOf(t, { placement, placed, address, rootName, object })
  const onDeleted = () => edits.drop(objectKey)
  const menu = { project, address, root, deleteGate, onDeleted }
  return (
    <PageHeader
      title={words.title}
      description={words.why || undefined}
      actions={object ? <ObjectMenu {...menu} object={object} /> : undefined}
    />
  )
}

/** The other objects of the same service. */
function Others({
  shown: { project, objectKey, address, placement, root, edits },
  known,
}: {
  shown: Shown
  known?: Root
}) {
  const t = useT()
  if (!root || !placement) return null
  return (
    <div className="min-w-0 @3xl:w-56 @3xl:shrink-0">
      <Beside
        project={project}
        root={root}
        name={known?.title ?? root.name}
        views={besides(t, project, placement, root, known)}
        current={podIn(known, address) ?? objectKey}
        edits={edits}
      />
    </div>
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
  }: {
    placement?: Placement
    placed?: Placed
    address: ObjectAddress
    rootName?: string
    object?: Schemas.ObjectDocument
  },
): ObjectWords {
  if (address.resource === "pods" && address.group === "")
    return { title: t("objects.replica"), why: rootName ? t("objects.partOf", rootName) : "" }
  if (placement && placed) return objectWords(t, placement, placed, rootName)
  return { title: object?.origin.kind ?? address.name, why: "" }
}

/** The boxes of the map in one column, with each object of a group for itself. */
function besides(
  t: Translate,
  project: string,
  placement: Placement,
  ref: Ref,
  root: Root | undefined,
) {
  return listedOf(mapOf(placement, ref))
    .flatMap((box): Box[] =>
      box.type === "group"
        ? box.members.map((placed) => ({ id: refId(placed.object), type: "object", placed }))
        : [box],
    )
    .map((box) => boxView(t, box, { project, placement, ref, root }))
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
    tone: isWarning(problem) ? "warn" : "fail",
    message: problemWords(t, problem).is,
  }))
  return refused
    ? [{ line: refused.line, tone: "fail", message: t("yaml.refused") }, ...marks]
    : marks
}

const none: YamlProblem[] = []

const apiVersionOf = ({ group, version }: ObjectAddress) =>
  group ? `${group}/${version}` : version

/** The object by name, and what ties it to the others. */
function YamlHeader({
  shown: { project, objectKey, address, placement, root, edits },
  known,
  of,
  editable,
}: {
  shown: Shown
  known?: Root
  of: Ref
  editable: boolean
}) {
  const t = useT()
  return (
    <header className="flex min-h-11 min-w-0 flex-wrap items-center gap-x-3 gap-y-1 border-b border-v2-border px-4 py-2">
      {known && address.resource === "pods" && known.pods.length > 1 ? (
        <PodSelect project={project} root={known} pod={address.name} />
      ) : (
        <h2 className="min-w-0 truncate font-mono text-xs text-secondary" translate="no">
          {label(of)}
        </h2>
      )}
      {editable ? (
        <EditBadge edits={edits} object={objectKey} />
      ) : (
        <Badge variant="secondary">{t("objects.viewOnly")}</Badge>
      )}
      {placement ? <Relation placement={placement} of={of} root={root} /> : null}
    </header>
  )
}

function Yaml({
  shown,
  known,
  placed,
  object,
  editable,
  gate,
  onEditor,
}: {
  shown: Shown
  known?: Root
  placed?: Placed
  object: Schemas.ObjectDocument
  editable: boolean
  gate: Gate
  onEditor: (handle: YamlEditorHandle) => void
}) {
  const t = useT()
  const { project, objectKey, address, placement, root, roots, edits } = shown
  const { kind } = object.origin
  const apiVersion = apiVersionOf(address)
  const schema = useQuery({ ...kindSchemaQuery(apiVersion, kind), enabled: editable })
  const edit = edits.edits[objectKey]
  const base = edit?.base ?? object.yaml
  const ref = { group: address.group, kind, name: address.name }
  const problems = edits.problems[objectKey] ?? none
  const refused = edits.refused?.key === objectKey ? edits.refused : undefined
  const marks = useMemo(() => marksOf(t, problems, refused), [t, problems, refused])
  const editOf = (text: string): ObjectEdit => ({
    key: objectKey,
    address: { ...address, resource: object.resource },
    apiVersion,
    ref,
    base,
    text,
  })
  return (
    <section className="min-w-0 overflow-clip rounded-lg border border-v2-border bg-card focus-within:border-ring">
      <YamlHeader shown={shown} known={known} of={ref} editable={editable} />
      <Notices
        project={project}
        object={object}
        address={address}
        placed={placed}
        placement={placement}
        root={root}
        roots={roots}
        editable={editable}
        gate={gate}
        unchecked={editable && schema.isError}
      />
      <Suspense fallback={<Skeleton variant="card" className="h-96 w-full" />}>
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
    </section>
  )
}
