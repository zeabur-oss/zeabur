// The inputs of a template or of a component's release: their words, and their values as text. A
// form keeps each value as the text a deploy sends: a string as it is, and any other value as
// JSON. The empty text is no value.
import type { Schemas } from "@/api/client"

export type TemplateInput = Schemas.TemplateInput
type InputSchema = Schemas.InputSchema

/** The input's label and description in `locale`, else in English. */
export function inputWords(input: TemplateInput | Schemas.TemplateGroup, locale: string) {
  const local = input.locales?.[locale]
  return {
    label: local?.label ?? input.label ?? input.name,
    description: local?.description ?? input.description,
  }
}

/** The text of a value. */
export function textOf(value: unknown): string {
  if (value == null) return ""
  return typeof value === "string" ? value : JSON.stringify(value)
}

/** The value a text stands for; a text that is no value of the type stays, for the server to
 * refuse. */
export function valueOf(schema: InputSchema, text: string): unknown {
  if (schema.type === "string") return text
  if (schema.type === "integer" && /^-?\d+$/.test(text)) return Number(text)
  try {
    return JSON.parse(text)
  } catch {
    return text
  }
}

/** The items of a list's text, each as text; `undefined` when it is no list. */
export function itemsOf(text: string): string[] | undefined {
  if (text === "") return []
  try {
    const items: unknown = JSON.parse(text)
    return Array.isArray(items) ? items.map(textOf) : undefined
  } catch {
    return undefined
  }
}

/** The first item of a list's text that the schema refuses. */
export const badItem = ({ items }: InputSchema, text: string) =>
  itemsOf(text)?.find((item) => misses(items?.pattern, item))

/** Whether an input is a list that a form edits as lines. */
export const isLines = ({ items }: InputSchema) => items?.type === "string" && !items.format

/** A list's text from lines, one item each. */
export const textOfLines = (lines: string) =>
  JSON.stringify(
    lines
      .split("\n")
      .map((line) => line.trim())
      .filter(Boolean),
  )

/** Why a value is refused: a required one left empty, or one its schema refuses. A pattern
 * JavaScript cannot read is left to the server. */
export function inputProblem(input: TemplateInput, value: string): "empty" | "invalid" | undefined {
  if (value === "") return input.required ? "empty" : undefined
  return refused(input.schema, value) ? "invalid" : undefined
}

function refused(schema: InputSchema, value: string): boolean {
  if (schema.enum && !schema.enum.some((choice) => String(choice) === value)) return true
  switch (schema.type) {
    case "boolean":
      return value !== "true" && value !== "false"
    case "integer":
      return integerRefused(schema, value)
    case "string":
      return stringRefused(schema, value)
    case "array":
      return itemsOf(value) === undefined || badItem(schema, value) !== undefined
  }
  return false
}

function integerRefused(schema: InputSchema, value: string) {
  if (!/^-?\d+$/.test(value)) return true
  const n = Number(value)
  return (
    (schema.minimum != null && n < schema.minimum) || (schema.maximum != null && n > schema.maximum)
  )
}

function stringRefused(schema: InputSchema, value: string) {
  if (schema.maxLength != null && [...value].length > schema.maxLength) return true
  return misses(schema.pattern, value)
}

function misses(source: string | null | undefined, text: string) {
  if (source == null) return false
  let pattern: RegExp
  try {
    pattern = new RegExp(source, "u")
  } catch {
    return false
  }
  return !pattern.test(text)
}

/** The values that a form offers for an input that takes any value, by the input's name. */
const common: Record<string, string[]> = {
  retention: ["7d", "14d", "30d", "90d"],
  memoryLimit: ["512Mi", "768Mi", "1Gi", "2Gi"],
}

/** The choices for an input of a component: its schema's, else the common ones. `held`, the value
 * that holds now, is always one of them. */
export function choicesOf({ name, schema }: TemplateInput, held: string): string[] | undefined {
  if (schema.enum) return undefined
  const offered = schema.type === "string" ? common[name] : undefined
  if (!offered) return undefined
  return held === "" || offered.includes(held) ? offered : [held, ...offered]
}

/** Settings most people leave alone. Without a default, the class needs a choice. */
export function componentInputs<T extends TemplateInput>(inputs: T[], hasDefaultClass: boolean) {
  const main: T[] = []
  const more: T[] = []
  for (const input of inputs) {
    const extra =
      input.generate ||
      input.name === "memoryLimit" ||
      (input.name === "storageClass" && hasDefaultClass)
    if (!input.required && extra) more.push(input)
    else main.push(input)
  }
  return { main, more }
}

/** Ungrouped fields first, then the groups in catalog order. */
export function inputBlocks<T extends TemplateInput>(
  inputs: T[],
  groups: Schemas.TemplateGroup[] = [],
) {
  return [undefined, ...groups]
    .map((group) => ({
      group,
      inputs: inputs.filter((i) => (i.group ?? undefined) === group?.name),
    }))
    .filter((block) => block.inputs.length > 0)
}
