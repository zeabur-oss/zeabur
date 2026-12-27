// Suggestions while a person writes an object's YAML, from the schema of its kind: the fields a
// mapping may still hold, the values a field takes, and the objects of the project it may name.
// Pointing at a field shows what it is for; asking for suggestions on it (Ctrl+Space) says the same.
import {
  autocompletion,
  type Completion,
  type CompletionContext,
  type CompletionResult,
} from "@codemirror/autocomplete"
import { EditorView, hoverTooltip, type Tooltip } from "@codemirror/view"

import {
  fieldAt,
  namingField,
  resolve,
  typeOf,
  valuesOf,
  type Field,
  type KindSchema,
  type ValueType,
} from "@/model/kind-schema"
import type { ObjectNames } from "@/model/yaml-check"
import { holderOf, keyOn, writingAt, type Writing } from "@/model/yaml-place"

export interface Assist {
  /** Nothing is suggested without it. */
  schema?: KindSchema
  names: ObjectNames
  /** What a type is called. */
  typeName: (type: ValueType) => string
}

type Ready = Assist & { schema: KindSchema }

const INDENT = "  "

/** What follows a field's name: its value on the same line, or a mapping or list under it. */
function after(field: Field, column: number): string {
  const under = `:\n${" ".repeat(column)}${INDENT}`
  const type = typeOf(field)
  return type === "object" ? under : type === "array" ? `${under}- ` : ": "
}

function fieldsHere(
  assist: Ready,
  lines: string[],
  index: number,
  writing: Extract<Writing, { type: "key" }>,
): Completion[] {
  const { schema, typeName } = assist
  const { path, keys } = holderOf(lines, index, writing.from)
  const holder = fieldAt(schema, path)
  // A name that is already followed by a colon is only renamed.
  const named = keyOn(lines[index] ?? "") !== undefined
  const written = new Set(keys)
  const required = new Set(holder?.schema.required)
  return Object.entries(holder?.schema.properties ?? {})
    .filter(([name]) => !written.has(name))
    .map(([name, property]) => {
      const field = resolve(schema, property)
      const type = typeOf(field)
      return {
        label: name,
        detail: type && typeName(type),
        info: field.schema.description,
        apply: named ? name : `${name}${after(field, writing.from)}`,
        boost: required.has(name) ? 1 : 0,
      }
    })
}

function valuesHere(
  { schema, names }: Ready,
  lines: string[],
  index: number,
  writing: Extract<Writing, { type: "value" }>,
): Completion[] {
  const { path } = holderOf(lines, index, writing.keyFrom)
  const field = fieldAt(schema, [...path, writing.key])
  const naming = namingField(fieldAt(schema, path)?.definition)
  const objects = naming?.field === writing.key ? (names[naming.kind] ?? []) : []
  return [...(field ? valuesOf(field) : []), ...objects].map((label) => ({ label }))
}

function suggest(context: CompletionContext, assist: Assist | undefined): CompletionResult | null {
  if (!assist?.schema) return null
  const ready = { ...assist, schema: assist.schema }
  const { doc } = context.state
  const line = doc.lineAt(context.pos)
  const writing = writingAt(line.text, context.pos - line.from)
  if (!writing || (writing.type === "key" && !writing.text && !context.explicit)) return null
  const lines = doc.toString().split("\n")
  const options =
    writing.type === "key"
      ? fieldsHere(ready, lines, line.number - 1, writing)
      : valuesHere(ready, lines, line.number - 1, writing)
  if (options.length === 0) return null
  return { from: line.from + writing.from, options, validFor: /^[\w.-]*$/ }
}

function describe(view: EditorView, position: number, assist: Assist | undefined): Tooltip | null {
  if (!assist?.schema) return null
  const { doc } = view.state
  const line = doc.lineAt(position)
  const key = keyOn(line.text)
  const offset = position - line.from
  if (!key || offset < key.from || offset > key.from + key.key.length) return null
  const { path } = holderOf(doc.toString().split("\n"), line.number - 1, key.from)
  const field = fieldAt(assist.schema, [...path, key.key])
  if (!field) return null
  const type = typeOf(field)
  if (!type && !field.schema.description) return null
  return {
    pos: line.from + key.from,
    end: line.from + key.from + key.key.length,
    above: true,
    create: () => ({ dom: tip(key.key, type && assist.typeName(type), field.schema.description) }),
  }
}

function tip(name: string, type: string | undefined, description: string | undefined): HTMLElement {
  const dom = document.createElement("div")
  dom.className = "cm-field-tip"
  const add = (tag: "span" | "p", text: string | undefined, className = "") => {
    if (!text) return
    const element = document.createElement(tag)
    element.className = className
    element.textContent = text
    dom.append(element)
  }
  add("span", name, "cm-field-tip-name")
  add("span", type, "cm-field-tip-type")
  add("p", description)
  return dom
}

/** The suggestions and descriptions, read afresh from `assist` each time: the schema arrives after
 * the editor. */
export const assistance = (assist: () => Assist | undefined) => [
  autocompletion({
    override: [(context) => suggest(context, assist())],
    icons: false,
  }),
  hoverTooltip((view, position) => describe(view, position, assist()), { hideOnChange: true }),
]
