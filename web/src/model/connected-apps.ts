// The apps that members sign in to with Zeabur Identity.
import type { MemberChange } from "@/api/members"
import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { nextRowId } from "@/lib/row-id"
import { fits } from "@/model/rules"

export type ConnectedApp = Schemas.ConnectedAppView

export const MAX_ADDRESSES = rules["MemberChange.connectApp.addresses"].maxItems

/** What the form of an app holds. `kind` is only for a new one. */
export interface AppForm {
  name: string
  kind: Schemas.AppKind
  /** One field each. The server compares an address exactly, so it is sent as it was typed. */
  addresses: { id: number; value: string }[]
  homeUrl: string
  clusterAccess: boolean
}

export const addressRow = (value = "") => ({ id: nextRowId(), value })

export const formOf = (app: ConnectedApp | undefined): AppForm => ({
  name: app?.name ?? "",
  kind: app?.kind ?? "server",
  addresses: (app?.addresses ?? [""]).map((value) => addressRow(value)),
  homeUrl: app?.homeUrl ?? "",
  clusterAccess: app?.clusterAccess ?? false,
})

export const validAppName = (name: string): boolean =>
  name !== "" && fits(name, rules["MemberChange.connectApp.name"])

/** The change that connects an app as `form` says, or makes `app` like it. */
export function appChange(form: AppForm, app: ConnectedApp | undefined): MemberChange {
  const { name, kind, addresses, homeUrl, clusterAccess } = form
  const wanted = {
    name,
    addresses: addresses.map(({ value }) => value),
    homeUrl: homeUrl || undefined,
    clusterAccess,
  }
  return app
    ? { op: "editApp", clientId: app.clientId, ...wanted }
    : { op: "connectApp", kind, ...wanted }
}

/** Where people reach the app: the host of its first address; nothing for an app on a person's
 * computer or one that signs in with a code. */
export function hostOf({ addresses: [address] }: ConnectedApp): string | undefined {
  const url = address === undefined ? null : URL.parse(address)
  return !url || url.protocol === "http:" ? undefined : url.host
}

/** The addresses `after` has and `before` has not, and the other way around. */
export const addressChanges = (before: readonly string[], after: readonly string[]) => ({
  added: after.filter((address) => !before.includes(address)),
  removed: before.filter((address) => !after.includes(address)),
})
