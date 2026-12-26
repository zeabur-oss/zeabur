// What is wrong with an object written as YAML, before the cluster is asked: YAML that cannot be
// read, fields against the kind's schema, and names of objects that the project does not have.
// kube-apiserver's dry run still decides.
import {
  isAlias,
  isMap,
  isScalar,
  isSeq,
  LineCounter,
  parseDocument,
  type Node,
  type Pair,
  type Scalar,
  type YAMLMap,
  type YAMLSeq,
} from "yaml"

import {
  isOpen,
  namingField,
  nearest,
  resolve,
  typeOf,
  type Field,
  type KindSchema,
  type NamedKind,
  type ValueType,
} from "@/model/kind-schema"

export type YamlProblem = {
  /** From 1. */
  line: number
  /** The text it is about, as offsets. */
  from: number
  to: number
} & (
  | { type: "syntax" }
  | { type: "unknown"; field: string; nearest?: string }
  | { type: "required"; field: string }
  | { type: "wrongType"; field: string; expected: ValueType; quoted?: string }
  | { type: "notAllowed"; field: string; value: string; allowed: string[]; nearest?: string }
  | { type: "missingObject"; kind: NamedKind; name: string; nearest?: string }
)

/** Only a missing object: it can be made after the change. */
export const isYamlWarning = (problem: YamlProblem) => problem.type === "missingObject"

/** The names of the project's objects of each kind; a kind that was not read is absent. */
export type ObjectNames = Partial<Record<NamedKind, readonly string[]>>

interface Checking {
  root: KindSchema
  names: ObjectNames
  report: (range: Range, problem: Found) => void
}

type Range = readonly [number, number]
type Found = YamlProblem extends infer P
  ? P extends YamlProblem
    ? Omit<P, "line" | "from" | "to">
    : never
  : never

/** The problems of `text` in the order of its lines. Without a schema, only YAML that cannot be
 * read. */
export function checkYaml(
  text: string,
  schema: KindSchema | undefined,
  names: ObjectNames = {},
): YamlProblem[] {
  const lines = new LineCounter()
  const document = parseDocument(text, { lineCounter: lines, keepSourceTokens: false })
  const problems: YamlProblem[] = []
  const report = ([from, to]: Range, problem: Found) =>
    problems.push({ ...problem, line: lines.linePos(from).line, from, to } as YamlProblem)
  for (const error of document.errors) {
    const [from, to] = error.pos
    report([Math.min(from, text.length), Math.min(to, text.length)], { type: "syntax" })
  }
  if (problems.length === 0 && schema && document.contents)
    checkNode(document.contents, resolve(schema, schema), "", { root: schema, names, report })
  return problems.toSorted((a, b) => a.from - b.from)
}

const rangeOf = (node: Node): Range => [node.range?.[0] ?? 0, node.range?.[1] ?? 0]

// kube-apiserver reads `null` as a field left out.
const isLeftOut = (node: Node) => isAlias(node) || (isScalar(node) && node.value === null)

function checkNode(node: Node, field: Field, name: string, checking: Checking) {
  if (isLeftOut(node)) return
  const expected = typeOf(field)
  if (expected && !holds(node, expected)) checkType(node, expected, name, checking)
  else if (isMap(node)) checkMap(node, field, checking)
  else if (isSeq(node)) checkList(node, field, name, checking)
  else if (isScalar(node)) checkValue(node.value, rangeOf(node), field, name, checking)
}

function checkType(node: Node, expected: ValueType, field: string, { report }: Checking) {
  const quoted = expected === "string" && isScalar(node) ? sourceOf(node) : undefined
  report(rangeOf(node), { type: "wrongType", field, expected, quoted })
}

const sourceOf = ({ source, value }: Scalar) => String(source ?? value)

function checkList(list: YAMLSeq, { schema: { items } }: Field, name: string, checking: Checking) {
  if (!items) return
  const item = resolve(checking.root, items)
  for (const child of list.items) checkNode(child as Node, item, name, checking)
}

const scalars: Record<Exclude<ValueType, "object" | "array">, (value: unknown) => boolean> = {
  string: (value) => typeof value === "string",
  boolean: (value) => typeof value === "boolean",
  integer: (value) => typeof value === "bigint" || Number.isInteger(value),
  number: (value) => typeof value === "number" || typeof value === "bigint",
}

function holds(node: Node, type: ValueType): boolean {
  if (type === "object") return isMap(node)
  if (type === "array") return isSeq(node)
  return isScalar(node) && scalars[type](node.value)
}

function checkValue(
  value: unknown,
  range: Range,
  { schema }: Field,
  field: string,
  { report }: Checking,
) {
  if (!schema.enum || schema.enum.includes(value)) return
  const allowed = schema.enum.map(String)
  const written = String(value)
  report(range, {
    type: "notAllowed",
    field,
    value: written,
    allowed,
    nearest: nearest(written, allowed),
  })
}

const keyOf = (pair: Pair) => (isScalar(pair.key) ? String(pair.key.value) : undefined)

type Entry = Pair<Node, Node | null>

function checkMap(map: YAMLMap, field: Field, checking: Checking) {
  const entries = map.items as Entry[]
  const written = new Set(entries.map(keyOf))
  for (const entry of entries) checkEntry(entry, field, written, checking)
  // `<<` merges another mapping in; the names are only known after it.
  const required = written.has("<<") ? [] : (field.schema.required ?? [])
  for (const name of required)
    if (!written.has(name)) checking.report(startOf(map), { type: "required", field: name })
  checkName(map, field, checking)
}

function checkEntry(
  entry: Entry,
  { schema }: Field,
  written: ReadonlySet<string | undefined>,
  checking: Checking,
) {
  const key = keyOf(entry)
  if (key === undefined || key === "<<") return
  const known = schema.properties?.[key]
  if (!known && !isOpen(schema)) {
    checking.report(rangeOf(entry.key), {
      type: "unknown",
      field: key,
      nearest: nearest(key, unwritten(schema, written)),
    })
    return
  }
  const next = known ?? otherValues(schema)
  if (next && entry.value) checkNode(entry.value, resolve(checking.root, next), key, checking)
}

const unwritten = ({ properties = {} }: KindSchema, written: ReadonlySet<string | undefined>) =>
  Object.keys(properties).filter((name) => !written.has(name))

const otherValues = ({ additionalProperties }: KindSchema) =>
  typeof additionalProperties === "object" ? additionalProperties : undefined

/** The first key of a mapping, or the mapping itself when it is empty. */
function startOf(map: YAMLMap): Range {
  const first = map.items[0]?.key as Node | undefined
  return first ? rangeOf(first) : rangeOf(map)
}

/** A field that names an object the project does not have, unless it is marked optional. */
function checkName(map: YAMLMap, { definition }: Field, { names, report }: Checking) {
  const naming = namingField(definition)
  const known = naming && names[naming.kind]
  if (!known || map.get("optional") === true) return
  const node = map.get(naming.field, true)
  if (!isScalar(node) || typeof node.value !== "string" || node.value === "") return
  if (known.includes(node.value)) return
  report(rangeOf(node), {
    type: "missingObject",
    kind: naming.kind,
    name: node.value,
    nearest: nearest(node.value, known),
  })
}

/** What the correction button writes, for a problem close to a right name. */
export const correctionOf = (problem: YamlProblem): string | undefined =>
  "nearest" in problem ? problem.nearest : undefined
