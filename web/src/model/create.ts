// Objects written as YAML, read here only to point at lines: the documents, what each names, the
// line of each field and of a syntax error. The server reads the YAML itself; what it refuses comes
// back as a document index and a field or line.
import { yamlLanguage } from "@codemirror/lang-yaml"

import type { Schemas } from "@/api/client"

type Tree = ReturnType<typeof yamlLanguage.parser.parse>
type Node = Tree["topNode"]

export interface YamlDocument {
  /** In written order, counting only documents that hold something. */
  index: number
  /** The document alone, as sent in its `create`. */
  text: string
  /** Its first line in the whole text, from 1. */
  line: number
  apiVersion?: string
  kind?: string
  name?: string
  namespace?: string
  /** Each field's line in the whole text: `metadata.name`, `spec.containers[0].image`. */
  lines: Map<string, number>
  /** The first line the YAML does not read on. */
  error?: number
}

const separator = /^(---|\.\.\.)(\s.*)?$/

/** The documents of `text`, each with its fields' lines. */
export function documentsOf(text: string): YamlDocument[] {
  const lines = text.split("\n")
  const chunks: { start: number; lines: string[] }[] = [{ start: 1, lines: [] }]
  lines.forEach((line, i) => {
    if (separator.test(line)) chunks.push({ start: i + 2, lines: [] })
    else chunks.at(-1)?.lines.push(line)
  })
  const documents: YamlDocument[] = []
  for (const chunk of chunks) {
    const body = chunk.lines.join("\n")
    if (!chunk.lines.some((l) => l.trim() !== "" && !l.trimStart().startsWith("#"))) continue
    documents.push(read(body, chunk.start, documents.length))
  }
  return documents
}

function read(text: string, start: number, index: number): YamlDocument {
  const tree = yamlLanguage.parser.parse(text)
  const lineAt = (offset: number) => start + text.slice(0, offset).split("\n").length - 1
  const lines = new Map<string, number>()
  const values = new Map<string, string>()
  let error: number | undefined
  tree.iterate({
    enter(node) {
      if (node.type.isError && error === undefined) error = lineAt(node.from)
    },
  })
  const scalar = (node: Node) =>
    node.name === "QuotedLiteral"
      ? text.slice(node.from + 1, node.to - 1)
      : node.name === "Literal"
        ? text.slice(node.from, node.to).trim()
        : undefined
  const pairOf = (pair: Node, path: string) => {
    const key = pair.getChild("Key")?.firstChild
    const name = key ? scalar(key) : undefined
    if (name === undefined) return
    const at = path ? `${path}.${name}` : name
    lines.set(at, lineAt(pair.from))
    const value = pair.lastChild
    if (!value || value.name === "Key" || value.name === ":") return
    const plain = scalar(value)
    if (plain !== undefined) values.set(at, plain)
    walk(value, at)
  }
  const itemOf = (item: Node, i: number, path: string) => {
    const at = `${path}[${i}]`
    lines.set(at, lineAt(item.from))
    walk(item.firstChild, at)
  }
  const walk = (node: Node | null, path: string) => {
    if (!node) return
    if (node.name === "BlockMapping" || node.name === "FlowMapping") {
      node.getChildren("Pair").forEach((pair) => pairOf(pair, path))
    } else if (node.name === "BlockSequence" || node.name === "FlowSequence") {
      node.getChildren("Item").forEach((item, i) => itemOf(item, i, path))
    } else {
      for (let child = node.firstChild; child; child = child.nextSibling) walk(child, path)
    }
  }
  walk(tree.topNode, "")
  return {
    index,
    text,
    line: start,
    apiVersion: values.get("apiVersion"),
    kind: values.get("kind"),
    name: values.get("metadata.name"),
    namespace: values.get("metadata.namespace"),
    lines,
    error,
  }
}

/** The line of `field` as kube-apiserver writes it (`spec.template.spec.containers[0].image`,
 * `metadata.labels[app]`), or of the nearest field around it; the document's first line when
 * none is written. */
export function lineOf(document: YamlDocument, field: string | undefined): number {
  let path = (field ?? "").replace(/\[([^\]\d][^\]]*)\]/g, ".$1")
  while (path) {
    const line = document.lines.get(path)
    if (line !== undefined) return line
    const cut = Math.max(path.lastIndexOf("."), path.lastIndexOf("["))
    path = cut > 0 ? path.slice(0, cut) : ""
  }
  return document.line
}

const groupOf = (apiVersion = "") => (apiVersion.includes("/") ? apiVersion.split("/")[0] : "")

/** The documents in the order the server creates them (`order`, from `previewCreateOrder`); as
 * written until it answers or when it answers for other documents. */
export function inOrder(
  documents: readonly YamlDocument[],
  order: readonly number[] | undefined,
): YamlDocument[] {
  if (order?.length !== documents.length) return [...documents]
  return order.flatMap((index) => documents[index] ?? [])
}

/** A kind the person may not create, at its line: a hint, for the plan says what the server
 * refuses. */
export interface Found {
  line: number
  document: number
  kind: string
}

/** The kind a document names, as discovery serves it. */
function servedKind(
  creatable: Schemas.CreatableList | undefined,
  document: YamlDocument,
): Schemas.CreatableKind | undefined {
  const group = groupOf(document.apiVersion)
  return creatable?.items.find((k) => k.group === group && k.kind === document.kind)
}

/** The documents whose kind `GET /creatable` says the person may not create. */
export function check(
  documents: readonly YamlDocument[],
  creatable: Schemas.CreatableList | undefined,
): Found[] {
  return documents
    .filter((d) => d.error === undefined && servedKind(creatable, d)?.access === "denied")
    .map((d) => ({ line: lineOf(d, "kind"), document: d.index, kind: d.kind ?? "" }))
}

/** The changes that create the documents, one per document, in written order. */
export function creates(documents: readonly YamlDocument[]): Schemas.Change[] {
  return documents.map((d) => ({ op: "create", yaml: d.text }))
}
