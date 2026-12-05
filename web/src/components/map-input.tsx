// A map of values as YAML. It goes to the API as JSON when the text reads as a YAML map, else as
// the text, for the server to refuse.
import { useEffect, useRef, useState } from "react"
import { parse, stringify } from "yaml"

import { YamlEditor } from "@/components/yaml-editor"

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
  useEffect(() => {
    latest.current = onValue
  })
  const [onChange] = useState(() => (text: string) => latest.current(mapOf(text)))
  return <YamlEditor initial={textOf(value)} label={label} size="field" onChange={onChange} />
}

const textOf = (value: unknown) => {
  if (typeof value !== "object" || value === null) return String(value ?? "")
  return Object.keys(value).length > 0 ? stringify(value) : ""
}

export function mapOf(text: string): unknown {
  if (text.trim() === "") return {}
  try {
    const value: unknown = parse(text)
    return typeof value === "object" && value !== null && !Array.isArray(value) ? value : text
  } catch {
    return text
  }
}
