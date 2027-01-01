// What a ConfigMap or Secret holds, for its editor and for the files made of it.
import { useQuery } from "@tanstack/react-query"

import { unreadWhy, shownData, type Schemas } from "@/api/client"
import { configMapsQuery, objectQuery } from "@/api/queries/objects"
import { projectQuery } from "@/api/queries/projects"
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

/** What one read of a ConfigMap or Secret gave. */
type Contents = {
  /** The version these contents belong to; a save names it. */
  resourceVersion?: string
  /** The keys whose values are text. */
  values: Record<string, string>
  /** A Secret's other keys. */
  binary: Record<string, Uint8Array<ArrayBuffer>>
  /** A ConfigMap's other keys, whose values the server leaves out. */
  binaryKeys: string[]
  /** A Secret's keys that did not decode. */
  unavailable: string[]
}

const secretContents = (object?: Schemas.ObjectDocument): Contents => {
  const { text, binary, unavailable } = secretKeys(object?.secretData ?? undefined)
  return {
    resourceVersion: object?.secretData ? (object.origin.resourceVersion ?? undefined) : undefined,
    values: text,
    binary,
    binaryKeys: [],
    unavailable,
  }
}

const configMapContents = (configMap?: Schemas.ConfigMapView): Contents => ({
  resourceVersion: configMap?.origin.resourceVersion ?? undefined,
  values: configMap?.data ?? {},
  binary: {},
  binaryKeys: configMap?.binaryKeys ?? [],
  unavailable: [],
})

/** Why edits that began at version `base` cannot be saved over these contents. */
export function saveProblem(
  { resourceVersion, unavailable }: Pick<Contents, "resourceVersion" | "unavailable">,
  base?: string,
): "stale" | "unavailable" | undefined {
  if (!resourceVersion || unavailable.length > 0) return "unavailable"
  return base && base !== resourceVersion ? "stale" : undefined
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
  const contents = secret
    ? secretContents(enabled ? shownData(object) : undefined)
    : configMapContents(shownData(configMaps)?.items.find((c) => c.origin.name === name))
  const resource = document.data?.resources.find((r) => r.kind === kind && r.name === name)
  return {
    ...contents,
    // What is shown after a failed read may be old.
    resourceVersion: read.error ? undefined : contents.resourceVersion,
    pending: read.isPending,
    error: unreadWhy(read),
    /** The tool that owns the object and would undo a change. */
    managed: resource?.provenance.tool ?? undefined,
    readers: resource?.attribution.owners ?? [],
  }
}
