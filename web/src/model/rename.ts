import type { Schemas } from "@/api/client"
import type { ObjectAddress } from "@/api/queries/objects"

/** The display name to write for what was typed; none for a blank or the default name. */
export function renamed(typed: string, { fallback }: { fallback: string }): string | undefined {
  const name = typed.trim()
  return name === "" || name === fallback ? undefined : name
}

/** The change that names a database or an object store on its operator's object. */
export const nameRoot = (
  { name, ...resource }: ObjectAddress,
  displayName: string | undefined,
): Schemas.Change => ({ op: "setRootDisplayName", resource, name, displayName })

/** A title for a database or an object store. Links and writes address it by `name`. */
export const storeTitle = (store: { name: string; displayName?: string | null }) =>
  store.displayName ?? store.name
