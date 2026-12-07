// Amounts of CPU and memory as Kubernetes writes them ("100m", "128Mi"), the form the API sends
// and the cluster takes, and as people write them ("0.1 cores", "128 MiB"). `parseQuantity` is
// the one reader of Kubernetes' form.

export type Dimension = "cpu" | "bytes"

type ResourceList = Readonly<Record<string, string>>

const quantityPattern =
  /^\+?(\d*)(?:\.(\d*))?(?:[eE]([+-]?\d+)|(n|u|m|k|M|G|T|P|E|Ki|Mi|Gi|Ti|Pi|Ei))?$/
const decimalPower: Record<string, number> = {
  n: -9,
  u: -6,
  m: -3,
  k: 3,
  M: 6,
  G: 9,
  T: 12,
  P: 15,
  E: 18,
}
const binaryPower = { Ki: 10, Mi: 20, Gi: 30, Ti: 40, Pi: 50, Ei: 60 } as const

/** A Kubernetes quantity [k8s-quantity] in units of 10^`exponent`, rounded up, as the server
 * reads it; `undefined` when it is not one. `parseQuantity("1.5Gi")` is 1610612736 and
 * `parseQuantity("100m", -3)` is 100.
 *
 * [k8s-quantity]: https://kubernetes.io/docs/reference/kubernetes-api/common-definitions/quantity/ */
export function parseQuantity(text: string, exponent = 0): number | undefined {
  const match = quantityPattern.exec(text.trim())
  const [, whole = "", fraction = "", decimal, suffix = ""] = match ?? []
  if (!match || whole + fraction === "") return undefined
  const shift =
    (decimal === undefined ? (decimalPower[suffix] ?? 0) : Number(decimal)) -
    fraction.length -
    exponent
  if (Math.abs(shift) > 60) return undefined
  const binary = binaryPower[suffix as keyof typeof binaryPower] ?? 0
  const value = BigInt(whole + fraction) * 2n ** BigInt(binary)
  const divisor = 10n ** BigInt(Math.max(-shift, 0))
  const scaled = (value * 10n ** BigInt(Math.max(shift, 0)) + divisor - 1n) / divisor
  return Number(scaled)
}

const humanCpu = /\s*(cores?|cpus?|核心|核)$/i
const humanBytes = /\s*(Ki|K|k|[MGTPE]i?)?B?$/

/** Cores for a CPU, bytes for memory and storage, from a Kubernetes quantity or as people write
 * it ("0.1 cores", "128 MiB"); `undefined` for anything else. A CPU takes only `m` as a suffix
 * and memory never `m`, so "512m" of memory is refused rather than read as half a byte. */
export function parseAmount(text: string, dimension: Dimension): number | undefined {
  const value = text.trim()
  if (dimension === "cpu") {
    const plain = value.replace(humanCpu, "")
    if (!/^[^a-zA-Z]*(m|[eE][+-]?\d+)?$/.test(plain)) return undefined
    const millicores = parseQuantity(plain, -3)
    return millicores === undefined ? undefined : millicores / 1000
  }
  const plain = value.replace(humanBytes, (_, unit: string = "") => (unit === "K" ? "k" : unit))
  return /[num]$/.test(plain) ? undefined : parseQuantity(plain)
}

/** The Kubernetes form of an amount: `100m`, `2`, `128Mi`, `5Gi`. */
export function kubeAmount(amount: number, dimension: Dimension): string {
  if (dimension === "cpu") {
    const millis = Math.round(amount * 1000)
    return millis % 1000 === 0 ? String(millis / 1000) : `${millis}m`
  }
  for (const unit of ["Ti", "Gi", "Mi", "Ki"] as const) {
    const factor = 2 ** binaryPower[unit]
    if (amount >= factor && amount % factor === 0) return `${amount / factor}${unit}`
  }
  return String(Math.round(amount))
}

/** What a person typed, as Kubernetes writes it; text that is not an amount stays as it is. */
export function toKube(text: string, dimension: Dimension): string {
  const amount = parseAmount(text, dimension)
  return amount === undefined ? text.trim() : kubeAmount(amount, dimension)
}

/** Whether Kubernetes accepts the text as a quantity (or it is empty). */
export function isAmount(text: string, dimension: Dimension): boolean {
  return text.trim() === "" || parseAmount(text, dimension) !== undefined
}

const binary = ["TiB", "GiB", "MiB", "KiB"] as const
const binaryFactor: Record<string, number> = {
  TiB: 2 ** 40,
  GiB: 2 ** 30,
  MiB: 2 ** 20,
  KiB: 2 ** 10,
}

/** Bytes in the largest binary unit that holds them without a fraction: `1500 MiB`, `5 GiB`. */
export function exactBytes(bytes: number): [string, string] {
  for (const unit of binary) {
    const factor = binaryFactor[unit] ?? 1
    if (bytes >= factor && bytes % factor === 0) return [String(bytes / factor), unit]
  }
  return [String(Math.round(bytes)), "B"]
}

/** Whether a reservation is more than its limit; an empty or invalid side never is. */
export function aboveLimit(request: string, limit: string, dimension: Dimension): boolean {
  const reserved = parseAmount(request, dimension)
  const most = parseAmount(limit, dimension)
  return reserved !== undefined && most !== undefined && reserved > most
}

/** The `cpu` of a core/v1 ResourceList in millicores; `undefined` when absent or not a quantity. */
export function millicoresOf(list: ResourceList | null | undefined): number | undefined {
  return list?.cpu === undefined ? undefined : parseQuantity(list.cpu, -3)
}

/** The `memory` of a core/v1 ResourceList in bytes; `undefined` when absent or not a quantity. */
export function memoryOf(list: ResourceList | null | undefined): number | undefined {
  return list?.memory === undefined ? undefined : parseQuantity(list.memory)
}

/** The `pods` of a core/v1 ResourceList; `undefined` when absent or not a quantity. */
export function podsOf(list: ResourceList | null | undefined): number | undefined {
  return list?.pods === undefined ? undefined : parseQuantity(list.pods)
}
