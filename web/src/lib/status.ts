import type { Schemas } from "@/api/client"

type Status = Schemas.Status

type Read = Status | null | undefined

/** A list from one read, as the server sends it: its items, or why it was not read. */
export type Listed<T> = { items: T[] } | { error: Status }

/** The items; `undefined` when the list was not read, which is not an empty list. */
export const listItems = <T>(list: Listed<T> | undefined): T[] | undefined =>
  list && "items" in list ? list.items : undefined

/** An object from one read, as the server sends it: its fields, or why it was not read. */
export type Loaded<T extends object> = T | { error: Status }

/** What the read gave; `undefined` when it was not read. */
export const loadedValue = <T extends object>(read: Loaded<T> | null | undefined): T | undefined =>
  read && !("error" in read) ? read : undefined

/** Why the list or the object was not read. */
export const unreadError = (read: object | { error: Status } | null | undefined) =>
  read && "error" in read ? (read.error as Status) : undefined

export const isNotInstalled = (error: Read): boolean => error?.code === 404
/** A 403, or a 401 when the cluster no longer accepts the credential. */
export const isRefused = (error: Read): boolean => error?.code === 401 || error?.code === 403

export type ProviderState = "installed" | "not-installed" | "refused" | "failed"

/** Whether an optional API's view read, is absent, was refused, or failed otherwise. */
export const providerState = (error: Read): ProviderState =>
  !error
    ? "installed"
    : isNotInstalled(error)
      ? "not-installed"
      : isRefused(error)
        ? "refused"
        : "failed"

/** The resource a refusal names, as `plural.group` (`ingresses.networking.k8s.io`). */
export function resourceOf(status: Status): string {
  const { kind = "", group = "" } = status.details ?? {}
  return group ? `${kind}.${group}` : kind
}

/** The errors of two reads, once for a resource that both name. */
export function mergeErrors(first: readonly Status[], second: readonly Status[]): Status[] {
  const named = new Set(first.map(resourceOf))
  return [...first, ...second.filter((error) => !named.has(resourceOf(error)))]
}

/** Why it did not read: each field with its message, else the server's message. */
export function reasonOf(status: Status): string {
  const causes = status.details?.causes ?? []
  return causes.length
    ? causes.map((c) => [c.field, c.message ?? c.reason].filter(Boolean).join(" ")).join("; ")
    : status.message
}

/** What did not read, in words: the object, the fields, and the server's message. */
export function invalidText(status: Status): string {
  const { kind, name } = status.details ?? {}
  const object = [kind, name].filter(Boolean).join(" ")
  return object ? `${object}: ${reasonOf(status)}` : reasonOf(status)
}

/** The errors that are neither a refusal nor an absent API. */
export const unusable = (errors: readonly Status[] | undefined): Status[] =>
  (errors ?? []).filter((e) => !isRefused(e) && !isNotInstalled(e))

/** What an error is about, for a list of what did not read. */
export const subjectOf = (status: Status): string => resourceOf(status) || status.message

/** Whether the object itself does not match its definition, not only some of its fields. */
export const unreadAsWhole = (errors: readonly Status[] | undefined): boolean =>
  (errors ?? []).some((e) => {
    const causes = e.details?.causes ?? []
    return e.code === 422 && (causes.length === 0 || causes.some((c) => !c.field))
  })
