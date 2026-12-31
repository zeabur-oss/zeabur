// A map of values as YAML. It goes to the API as JSON when the text reads as a YAML map, else as
// the text, for the server to refuse.
import { useEffect, useRef, useState } from "react"

import { YamlEditor, type YamlEditorHandle } from "@/components/yaml-editor"
import { readYaml, writeYaml } from "@/lib/yaml"

export function MapInput({
  label,
  value,
  onValue,
}: {
  label: string
  value: unknown
  onValue: (value: unknown) => void
}) {
  // The editor reads its callback once; the form's changes with every value.
  const latest = useRef(onValue)
  const fromEditor = useRef(value)
  const editor = useRef<YamlEditorHandle | null>(null)
  const replacing = useRef(false)
  useEffect(() => {
    latest.current = onValue
  })
  // A switch or picker above the editor changes the value too; the editor then shows it.
  useEffect(() => {
    const text = textAfter(value, fromEditor.current)
    if (text === undefined || !editor.current) return
    fromEditor.current = value
    replacing.current = true
    editor.current.replace(text)
    replacing.current = false
  }, [value])
  const [onChange] = useState(() => (text: string) => {
    if (replacing.current) return
    fromEditor.current = mapOf(text)
    latest.current(fromEditor.current)
  })
  const [onReady] = useState(() => (handle: YamlEditorHandle) => {
    editor.current = handle
  })
  return (
    <YamlEditor
      initial={textOf(value)}
      label={label}
      size="field"
      onChange={onChange}
      onReady={onReady}
    />
  )
}

/** The text to show for `value`, unless it is the one the editor sent. */
export const textAfter = (value: unknown, fromEditor: unknown) =>
  value === fromEditor ? undefined : textOf(value)

const textOf = (value: unknown) => {
  if (typeof value !== "object" || value === null) return String(value ?? "")
  return Object.keys(value).length > 0 ? writeYaml(value) : ""
}

export function mapOf(text: string): unknown {
  if (text.trim() === "") return {}
  try {
    const value: unknown = readYaml(text)
    return typeof value === "object" && value !== null && !Array.isArray(value) ? value : text
  } catch {
    return text
  }
}
