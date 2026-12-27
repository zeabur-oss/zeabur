// What a ConfigMap or Secret holds, for its editor and for the files made of it.
import { useQuery } from "@tanstack/react-query"

import { unreadWhy, shownData } from "@/api/client"
import { configMapsQuery, objectQuery, projectQuery } from "@/api/queries"
import { addressOf } from "@/lib/objects"
import { decodeSecretValue } from "@/lib/secret-data"

export type DataKind = "ConfigMap" | "Secret"

/** A Secret's keys from its `data`: text values decoded, the rest as bytes. */
export function secretKeys(data: Record<string, string> = {}): {
  text: Record<string, string>
  unavailable: string[]
  binary: Record<string, Uint8Array<ArrayBuffer>>
} {
  const text: Record<string, string> = Object.create(null)
  const binary: Record<string, Uint8Array<ArrayBuffer>> = Object.create(null)
  const unavailable: string[] = []
  for (const [key, base64] of Object.entries(data)) {
    const value = decodeSecretValue(base64)
    if (!value) unavailable.push(key)
    else if (value.text === undefined) binary[key] = value.bytes
    else text[key] = value.text
  }
  return { text, binary, unavailable }
}

/** The keys of a ConfigMap or Secret; read only while `enabled`, since a Secret's are shown on
 * request. */
export function useDataObject(
  project: string,
  kind: DataKind,
  name: string,
  { enabled = true }: { enabled?: boolean } = {},
) {
  const secret = kind === "Secret"
  const document = useQuery(projectQuery(project))
  const configMaps = useQuery({ ...configMapsQuery(project), enabled: enabled && !secret })
  const object = useQuery({
    ...objectQuery(
      project,
      addressOf("Secret", name) ?? { group: "", version: "v1", resource: "secrets", name },
    ),
    enabled: enabled && secret,
  })
  const read = secret ? object : configMaps
  const configMap = shownData(configMaps)?.items.find((c) => c.origin.name === name)
  const revealed = secret && enabled ? shownData(object) : undefined
  const { text, binary, unavailable } = secretKeys(revealed?.secretData ?? undefined)
  const origin = secret ? revealed?.secretData && revealed.origin : configMap?.origin
  const resource = document.data?.resources.find((r) => r.kind === kind && r.name === name)
  return {
    resourceVersion: read.error ? undefined : (origin?.resourceVersion ?? undefined),
    unavailable,
    /** The keys whose values are text. */
    values: secret ? text : (configMap?.data ?? {}),
    /** A Secret's other keys. */
    binary,
    /** A ConfigMap's other keys, whose values the server leaves out. */
    binaryKeys: secret ? [] : (configMap?.binaryKeys ?? []),
    pending: read.isPending,
    error: unreadWhy(read),
    /** The tool that owns the object and would undo a change. */
    managed: resource?.provenance.tool ?? undefined,
    readers: resource?.attribution.owners ?? [],
  }
}
