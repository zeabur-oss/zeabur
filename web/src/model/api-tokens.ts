// API tokens: their names, how long one lasts, and the kubeconfig of a new one.
import { parseDocument } from "yaml"

import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { fits } from "@/model/rules"

export type ApiToken = Schemas.ApiTokenView
export type IssuedToken = Schemas.IssuedTokenView

/** The lifetimes offered, in seconds. kube-apiserver may cut any of them short. */
export const LIFETIMES = [3600, 86_400, 7 * 86_400, 30 * 86_400, 90 * 86_400, 365 * 86_400]
export const DEFAULT_LIFETIME = 30 * 86_400

export const validName = (name: string): boolean =>
  fits(name, rules["MemberChange.createToken.name"])

export function expired(expiresAt: string | null | undefined, now: number): boolean {
  return expiresAt != null && Date.parse(expiresAt) <= now
}

/** The first to expire first, so the expired ones lead; a token without a recorded expiry last. */
export function sortTokens(tokens: readonly ApiToken[]): ApiToken[] {
  const end = ({ expiresAt }: ApiToken) => (expiresAt ? Date.parse(expiresAt) : Infinity)
  return tokens.toSorted((a, b) => end(a) - end(b) || a.name.localeCompare(b.name))
}

export type TokenPlace = Schemas.TokenPlace

/** The places as they are shown: those with the same difference are one line, and one with a
 * binding to name is a line of its own. */
export function rightsLines(
  places: readonly TokenPlace[],
): { names: string[]; place: TokenPlace }[] {
  const lines = new Map<string, { names: string[]; place: TokenPlace }>()
  for (const place of places) {
    const own = place.outside.length + place.groups.length > 0 || !place.namespace
    const key = own
      ? `own ${place.namespace ?? ""}`
      : `${place.more.join(" ")}/${place.missing.join(" ")}`
    const line = lines.get(key) ?? { names: [], place }
    if (place.namespace) line.names.push(place.namespace)
    lines.set(key, line)
  }
  return [...lines.values()]
}

/** The tokens with a role in `project`, in the order of the list. */
export const projectTokens = (tokens: readonly ApiToken[], project: string) =>
  sortTokens(tokens).flatMap((token) => {
    const grant = token.projects.find((g) => g.project === project)
    return grant ? [{ token, role: grant.role }] : []
  })

const SERVER = ["clusters", 0, "cluster", "server"]

/** The Kubernetes API address in a token's kubeconfig; empty when no administrator set one. */
export function serverOf(kubeconfig: string): string {
  const server = parseDocument(kubeconfig).getIn(SERVER)
  return typeof server === "string" ? server : ""
}

export function withServer(kubeconfig: string, server: string): string {
  const doc = parseDocument(kubeconfig)
  doc.setIn(SERVER, server)
  // Without a limit, a long value is not folded over lines.
  return doc.toString({ lineWidth: 0 })
}

/** Whether a client can use `address` to reach the Kubernetes API. */
export const validAddress = (address: string): boolean =>
  URL.canParse(address) && new URL(address).protocol === "https:"
