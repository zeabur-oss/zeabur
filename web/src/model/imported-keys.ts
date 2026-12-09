import type { Schemas } from "@/api/client"

/** One variable an `envFrom` import gives: the key's name with the prefix, and its value when
 * it is known. A Secret's value is known once revealed; a binary ConfigMap key has none. */
export interface ImportedKey {
  name: string
  key: string
  value?: string
  binary?: boolean
}

/** The variables `imported` gives, in key order, from the ConfigMap's text `data`, the
 * Secret's `revealed` values, or the key names the server read; `undefined` when only the
 * number of keys is known. */
export function importedKeys(
  imported: Pick<Schemas.ImportedEnv, "keys" | "prefix">,
  data?: Record<string, string>,
  revealed?: Record<string, { value: string }>,
): ImportedKey[] | undefined {
  const known = data ?? revealed
  const keys = [...new Set([...(imported.keys ?? []), ...Object.keys(known ?? {})])].sort()
  if (!imported.keys && !known) return undefined
  const prefix = imported.prefix ?? ""
  return keys.map((key) => {
    const value = data ? data[key] : revealed?.[key]?.value
    return {
      name: `${prefix}${key}`,
      key,
      value,
      binary: data !== undefined && value === undefined,
    }
  })
}
