// A map input's value as YAML. It goes to the API as JSON when the text reads as a YAML map, else
// as the text, for the server to refuse.
import { useEffect, useRef, useState } from "react"
import { parse } from "yaml"

import type { Schemas } from "@/api/client"
import { YamlEditor } from "@/components/yaml-editor"
import { toYaml } from "@/lib/yaml-out"

export function MapInput({
  label,
  value,
  onValue,
}: {
  label: string
  value: Schemas.InputValue | null | undefined
  onValue: (value: Schemas.InputValue) => void
}) {
  // The editor reads its callback once; the form's changes with every value.
  const latest = useRef(onValue)
  useEffect(() => {
    latest.current = onValue
  })
  const [onChange] = useState(() => (text: string) => latest.current(mapOf(text)))
  return <YamlEditor initial={textOf(value)} label={label} size="field" onChange={onChange} />
}

const textOf = (value: Schemas.InputValue | null | undefined) =>
  typeof value === "object" && value !== null ? toYaml([value]) : String(value ?? "")

export function mapOf(text: string): Schemas.InputValue {
  if (text.trim() === "") return ""
  try {
    const value: unknown = parse(text)
    // A list inside the map stays in it: the server names the field it cannot take.
    return typeof value === "object" && value !== null && !Array.isArray(value)
      ? (value as Schemas.InputValue)
      : text
  } catch {
    return text
  }
}
