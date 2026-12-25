// A box of the map as text, a link and a state.
import type { Translate } from "@/i18n"
import { refId, type Ref } from "@/lib/objects"
import { objectLink, serviceLink } from "@/lib/place"
import { keyOf, type Box, type Placement } from "@/model/object-map"
import type { Health } from "@/model/service"
import type { Root } from "@/routes/objects/roots"
import { absentTitle, label, objectWords } from "@/routes/objects/words"

export interface BoxView {
  id: string
  title: string
  /** Its kind, in the words of Kubernetes. */
  kind: string
  /** Its name; the map shows it only when two boxes have one title. */
  name?: string
  why: string
  /** `none`: not there, or not readable. */
  border: "solid" | "dashed" | "none"
  health?: Health
  link?: ReturnType<typeof objectLink> | ReturnType<typeof serviceLink>
  /** In the address of the editor. */
  object?: string
}

const podKey = (name: string) => `core/v1/pods/${name}`

interface Context {
  project: string
  placement: Placement
  /** What the map is of, with its state and replicas when they are known. */
  ref: Ref
  root?: Root
}

type Of<T extends Box["type"]> = Extract<Box, { type: T }>

const rootTitle = ({ ref, root }: Context) => root?.title ?? ref.name

export function boxView(t: Translate, box: Box, context: Context): BoxView {
  switch (box.type) {
    case "object":
      return objectBox(t, box, context)
    case "absent":
      return absentBox(t, box)
    case "group":
      return groupBox(t, box, context)
    case "generated":
      return box.kind === "Job" ? runsBox(t, box, context) : replicasBox(t, box, context)
  }
}

function objectBox(t: Translate, { id, placed }: Of<"object">, context: Context): BoxView {
  const { project, placement, ref, root } = context
  const key = keyOf(placed)
  return {
    id,
    ...objectWords(t, placement, placed, rootTitle(context)),
    kind: placed.object.kind,
    name: placed.object.name,
    border: placed.madeBy ? "dashed" : "solid",
    health: id === refId(ref) ? root?.health : undefined,
    link: key ? objectLink(project, key, ref) : undefined,
    object: key,
  }
}

const absentBox = (t: Translate, { id, purpose, ref, target }: Of<"absent">): BoxView => ({
  id,
  title: absentTitle(t, purpose, ref),
  kind: ref.kind,
  name: ref.name,
  why: t(target === "missing" ? "objects.missing" : "objects.unknown"),
  border: "none",
})

function groupBox(t: Translate, { id, kind, members }: Of<"group">, context: Context): BoxView {
  const { project, placement, ref } = context
  const [first] = members
  const key = first && keyOf(first)
  return {
    id,
    title: t("objects.many", members.length, kind),
    kind,
    why: first ? objectWords(t, placement, first, rootTitle(context)).title : "",
    border: members.every((m) => m.madeBy) ? "dashed" : "solid",
    link: key ? objectLink(project, key, ref) : undefined,
  }
}

const runsBox = (
  t: Translate,
  { id, count }: Of<"generated">,
  { project, ref: { kind, name } }: Context,
): BoxView => ({
  id,
  title: t("objects.runs", count),
  kind: "Job",
  why: t("objects.runsWhy"),
  border: "dashed",
  link: serviceLink(project, { kind, name }),
})

function replicasBox(t: Translate, { id, count }: Of<"generated">, context: Context): BoxView {
  const { project, ref, root } = context
  const pod = root?.pods[0]
  return {
    id,
    title: t("objects.replicas", count),
    kind: "Pod",
    name: pod,
    why: t("objects.replicasWhy", rootTitle(context)),
    border: "dashed",
    health: root?.health,
    link: pod ? objectLink(project, podKey(pod), ref) : undefined,
    object: pod && podKey(pod),
  }
}

/** `Kind`, or `Kind/name` when another box has the same title. */
export const kindLine = (view: BoxView, all: readonly BoxView[]) =>
  view.name && all.some((other) => other.id !== view.id && other.title === view.title)
    ? label({ kind: view.kind, name: view.name })
    : view.kind
