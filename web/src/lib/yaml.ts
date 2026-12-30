// The YAML of Kubernetes objects, read and written as Zeabur's API and `kubectl` read it: `yes` is
// a boolean and `0755` is octal, so text like that is quoted. `fixtures/yaml.json` has the cases;
// `read_options` in crates/zeabur-graph/src/manifest.rs is the server's side.
import {
  isScalar,
  parseDocument,
  stringify,
  visit,
  type DocumentOptions,
  type ParseOptions,
  type SchemaOptions,
  type Tags,
} from "yaml"

// YAML 1.1 without what go-yaml leaves out, `12:30` as a number and `2024-01-01` as a date, and
// with `0o7`, which it adds.
const customTags = (tags: Tags): Tags => [
  ...tags.filter(
    (tag) =>
      typeof tag === "string" ||
      (tag.default !== "key" && !tag.tag.endsWith(":timestamp") && formatOf(tag) !== "TIME"),
  ),
  "intOct",
]

const formatOf = (tag: object) => ("format" in tag ? tag.format : undefined)

/** A key as it was written: `on`, not `true`. */
const keyText = (key: unknown) =>
  isScalar(key) ? (typeof key.value !== "string" && key.source) || key.value : key

const kubernetes: ParseOptions & SchemaOptions = {
  schema: "yaml-1.1",
  compat: "yaml-1.1",
  customTags,
  uniqueKeys: (a, b) => keyText(a) === keyText(b),
}

/** `text` as a document; a key is the text that was written, such as `on`. */
export function readDocument(
  text: string,
  options?: ParseOptions & DocumentOptions & SchemaOptions,
) {
  const document = parseDocument(text, { ...kubernetes, ...options })
  visit(document, {
    Pair(_, { key }) {
      if (isScalar(key)) key.value = keyText(key)
    },
  })
  return document
}

/** The value of `text`, or an error when it does not read. */
export function readYaml(text: string): unknown {
  const document = readDocument(text, { merge: true })
  const [error] = document.errors
  if (error) throw error
  return document.toJS()
}

export const writeYaml = (value: unknown) => stringify(value, { ...kubernetes, lineWidth: 0 })
