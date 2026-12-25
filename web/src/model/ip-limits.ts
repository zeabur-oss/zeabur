// IP limits: the addresses that may open a domain (a Traefik `ipAllowList` middleware on its
// Ingress) and the addresses a service's pods may connect to (a NetworkPolicy).
import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"

/** Entries of a list typed one per line, or separated by commas or spaces. */
export function splitAddresses(text: string): string[] {
  return [...new Set(text.split(/[\s,]+/).filter(Boolean))]
}

const V4 = /^(25[0-5]|2[0-4]\d|1?\d?\d)(\.(25[0-5]|2[0-4]\d|1?\d?\d)){3}$/
const V6 = /^[0-9a-f:.]*:[0-9a-f:.]*$/i

/** Whether `entry` reads as an IP address or a CIDR range. The plan checks it again. */
export function isAddress(entry: string): boolean {
  const [address = "", prefix, ...rest] = entry.split("/")
  if (rest.length > 0) return false
  const v4 = V4.test(address)
  if (!v4 && !(V6.test(address) && address.length >= 2)) return false
  if (prefix === undefined) return true
  return /^\d{1,3}$/.test(prefix) && Number(prefix) <= (v4 ? 32 : 128)
}

/** An address as bits: 32 for IPv4, 128 for IPv6. */
function bitsOf(address: string): string | undefined {
  const mapped = /^::ffff:(\d+\.\d+\.\d+\.\d+)$/i.exec(address)?.[1]
  const v4 = mapped ?? address
  if (V4.test(v4))
    return v4
      .split(".")
      .map((part) => Number(part).toString(2).padStart(8, "0"))
      .join("")
  if (!URL.canParse(`http://[${address}]`)) return undefined
  // The URL parser writes IPv6 in one way: lower-case hex, with at most one `::`.
  const [head = "", tail] = new URL(`http://[${address}]`).hostname.slice(1, -1).split("::")
  const groups = (text: string) => text.split(":").filter(Boolean)
  const [before, after] = [groups(head), groups(tail ?? "")]
  const zeros = Array.from({ length: 8 - before.length - after.length }, () => "0")
  return [...before, ...zeros, ...after]
    .map((group) => Number.parseInt(group, 16).toString(2).padStart(16, "0"))
    .join("")
}

/** Whether the IP address or CIDR range `cidr` includes `address`. */
export function includesAddress(cidr: string, address: string): boolean {
  const [network = "", prefix] = cidr.split("/")
  const [range, bits] = [bitsOf(network), bitsOf(address)]
  if (!range || range.length !== bits?.length) return false
  return bits.startsWith(range.slice(0, prefix === undefined ? undefined : Number(prefix)))
}

/** The entries of `cidrs` that are neither an IP address nor a CIDR range. */
export const badAddresses = (cidrs: string[]) => cidrs.filter((c) => !isAddress(c))

/** The entries under `key:` in a Kubernetes object's YAML, as a block or a flow list. */
function listUnder(yaml: string | undefined, key: string): string[] {
  const lines = (yaml ?? "").split("\n")
  const at = lines.findIndex((line) => line.trim().startsWith(`${key}:`))
  const head = lines[at]
  if (head === undefined) return []
  const inline = head.slice(head.indexOf(":") + 1).trim()
  if (inline.startsWith("[")) return splitAddresses(inline.replace(/[[\]"']/g, " "))
  const indent = head.length - head.trimStart().length
  const out: string[] = []
  for (const line of lines.slice(at + 1)) {
    const item = /^(\s*)-\s+(.+)$/.exec(line)
    if (!item || (item[1] ?? "").length < indent) break
    out.push((item[2] ?? "").replace(/^["']|["']$/g, ""))
  }
  return out
}

/** The addresses a Traefik `ipAllowList` Middleware lets through. */
export const sourceRangeOf = (yaml: string | undefined) => listUnder(yaml, "sourceRange")

/** Which addresses may open a domain (`in`, a Traefik `ipAllowList` on its Ingress) or which a
 * service's pods may connect to (`out`, Zeabur's egress NetworkPolicy). */
export type Kind = "in" | "out"

export interface Was {
  on: boolean
  cidrs: string[]
}

/** Why a form's addresses cannot be reviewed yet. */
export function problemOf(kind: Kind, on: boolean, cidrs: string[]): "bad" | "none" | undefined {
  if (!on) return undefined
  if (badAddresses(cidrs).length > 0) return "bad"
  return kind === "in" && cidrs.length === 0 ? "none" : undefined
}

/** Whether the form asks for what is already there. */
export function isUnchanged(was: Was, on: boolean, cidrs: string[]): boolean {
  if (on !== was.on) return false
  return !on || cidrs.join() === was.cidrs.join()
}

/** The addresses an Ingress lets through now: `loading` until read, and `unknown` with the
 * error when its Middleware cannot be read. */
export type Allowed =
  | { is: "known"; cidrs: string[] }
  | { is: "loading" }
  | { is: "unknown"; error: unknown }

/** What the form has typed or switched; each part is unset until changed. */
export interface AllowForm {
  on?: boolean
  text?: string
}

/** An Ingress's allow list as the form has it, and the change it asks for. A list that is not
 * known changes nothing: it is not "on, empty". */
export function allowOf(
  ingress: { name: string; listed: boolean },
  allowed: Allowed,
  form: AllowForm,
) {
  const was = { on: ingress.listed, cidrs: allowed.is === "known" ? allowed.cidrs : [] }
  const on = form.on ?? was.on
  const text = form.text ?? was.cidrs.join("\n")
  const cidrs = splitAddresses(text)
  const changes =
    allowed.is !== "known" || isUnchanged(was, on, cidrs)
      ? []
      : [allowChange(ingress.name, on, cidrs)]
  return { on, text, cidrs, changes }
}

/** The change of an Ingress's allow list. */
export function allowChange(ingress: string, on: boolean, cidrs: string[]): Schemas.Change {
  return {
    op: "ipAllow",
    route: { kind: "Ingress", name: ingress },
    enabled: on,
    cidrs: on ? cidrs : [],
  }
}

/** The change of a service's egress limit. */
export function egressChange(
  workload: Schemas.WorkloadRef,
  on: boolean,
  cidrs: string[],
): Schemas.Change {
  return { op: "egressLimit", workload, enabled: on, cidrs: on ? cidrs : [] }
}

/** What a limit of the plan does, in a sentence. */
export function limitSentence(
  t: Translate,
  change: Extract<Schemas.Change, { op: "ipAllow" | "egressLimit" }>,
): string {
  const list = t("common.list", change.cidrs ?? [])
  if (change.op === "ipAllow")
    return change.enabled
      ? t("confirm.ipAllow", change.route.name, list)
      : t("confirm.ipAllowOff", change.route.name)
  const name = change.workload.name
  if (!change.enabled) return t("confirm.egressLimitOff", name)
  return list ? t("confirm.egressLimit", name, list) : t("confirm.egressLimitNone", name)
}
