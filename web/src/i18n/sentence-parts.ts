// What the three catalogues' hand-written problem sentences share: the parameters' type and the
// helpers that read them. Diagnoses, gaps and traces are in src/i18n/server.

/** A server sentence's parameters, by name. */
export type P = Record<string, string>

/** The object a problem names in Chinese: its name, else its resource (in its namespace). */
export const thingZh = (p: P, here: string) =>
  p.name ?? (p.resource ? `${p.namespace ? `${p.namespace} ${here} ` : ""}${p.resource}` : "")

/** A list in Chinese, with a space where its 和 meets a path or a Latin word (「api、web 和 worker」). */
export function listZh(locale: "zh-TW" | "zh-CN", items: string[]): string {
  const parts = new Intl.ListFormat(locale).formatToParts(items)
  return parts
    .map((part, i) => {
      if (part.type !== "literal" || !/\p{Script=Han}/u.test(part.value)) return part.value
      const before = /[A-Za-z0-9]$/.test(parts[i - 1]?.value ?? "") ? " " : ""
      const after = /^[A-Za-z0-9/]/.test(parts[i + 1]?.value ?? "") ? " " : ""
      return `${before}${part.value}${after}`
    })
    .join("")
}

/** A weekday's short name (0 is Sunday). */
export function weekdayName(locale: string, day: number, weekday: "long" | "short" = "short") {
  const at = Date.UTC(2023, 0, 1) + day * 86_400_000
  return Number.isNaN(at)
    ? ""
    : new Intl.DateTimeFormat(locale, { weekday, timeZone: "UTC" }).format(at)
}

/** A space where Han text meets a Latin word ("檢視 Secrets 需要…"). */
export const latinStart = (text: string) => (/^[A-Za-z0-9/]/.test(text) ? " " : "")
export const latinEnd = (text: string) => (/[A-Za-z0-9/]$/.test(text) ? " " : "")

/** What happened to a subject ("redis keeps restarting"), or alone without one ("Keeps restarting"). */
export const didEn = (what: string) => (subject: string) =>
  subject ? `${subject} ${what}` : `${what.charAt(0).toUpperCase()}${what.slice(1)}`
export const didZh = (what: string) => (subject: string) => `${subject}${latinEnd(subject)}${what}`

/** A wait in its largest unit, rounded up: 90 s is 2 minutes. */
export const waitZh = (s: number, [second, minute, hour]: [string, string, string]) =>
  s < 60
    ? `${s} ${second}`
    : s < 3600
      ? `${Math.ceil(s / 60)} ${minute}`
      : `${Math.ceil(s / 3600)} ${hour}`

/** A container by its service, or the service alone when the container has its name. */
export const containerZh = (p: Record<string, string | undefined>) =>
  !p.service || p.container === p.service
    ? (p.service ?? p.container)
    : `${p.service} 的 ${p.container}`

/** The items of a comma-separated parameter. */
export const items = (value: string | undefined) => (value ?? "").split(",")

/** `words` joined by `separator`, the last one by `last`. */
export const joinWords = (words: string[], separator: string, last: string) =>
  words.length > 1
    ? `${words.slice(0, -1).join(separator)}${last}${words.at(-1)}`
    : words.join(separator)

/** A number of seconds as whole minutes when it is, else as seconds. */
export function durationOf(
  value: string | undefined,
  seconds: (n: number) => string,
  minutes: (n: number) => string,
) {
  const n = Number(value)
  return n >= 60 && n % 60 === 0 ? minutes(n / 60) : seconds(n)
}

/** A Kubernetes size as people read it: `10Gi` is `10 GiB`. */
export const readableSize = (size = "") => size.replace(/(\d)([KMGTPE]i)$/, "$1 $2B")
