// The English sentences `zeaburctl lint` prints, taken from this catalogue. To write them again:
// bun src/test/cli-sentences.ts
import { writeFileSync } from "node:fs"
import { resolve } from "node:path"

import { serverEn } from "@/i18n/server/en"

type Wording = { when?: Record<string, string>; text: string }

export const cliSentencesFile = resolve(
  import.meta.dir,
  "../../../crates/zeaburctl/src/sentences.json",
)

const printed = /^sentence\.(gap\..+|diagnosis\.\w+\.(?:cause|fix)(?:\..+)?)$/

const cuts = ["otherNamespaces", "outside", "published", "connections"]
/** Every selection of `cuts`, in its order. */
const someCuts = Array.from({ length: 2 ** cuts.length - 1 }, (_, i) =>
  cuts.filter((_, at) => ((i + 1) >> at) & 1).join(","),
)

/** The values of `name` that change the wording of `source`: `""` for none, `","` for a list,
 * `">1"` for a number of several. */
function deciding(source: string, name: string): string[] {
  if (name === "cuts") return ["", ...someCuts]
  const values = [...source.matchAll(new RegExp(`p\\.${name} === "(\\w+)"`, "g"))].map(
    (m) => m[1] ?? "",
  )
  const optional = new RegExp(`!p\\.${name}\\b|p\\.${name} \\? `).test(source)
  return [
    ...values.filter((v) => v !== "none"),
    ...(source.includes(`Number(p.${name}) === 1`) ? ["1"] : []),
    ...(source.includes(`Number(p.${name}) > 1`) ? [">1"] : []),
    ...(optional ? [""] : []),
    ...(source.includes(`items(p.${name})`) ? [","] : []),
  ]
}

/** A number above 1 that no sentence has, in place of the parameter at `at`. */
const several = (at: number) => String(900_000_000 + at)

function wordings(say: (p: Record<string, string>) => string): Wording[] {
  const source = String(say)
  if (/Number\(p\.\w+\)(?! === 1\b| > 1\b)/.test(source))
    throw new Error(`zeaburctl can't choose a wording by this number: ${source}`)
  const names = [...new Set([...source.matchAll(/\bp\.(\w+)/g)].map((m) => m[1] ?? ""))]
  let cases: Record<string, string>[] = [{}]
  for (const name of names)
    cases = cases.flatMap((when) => [
      ...deciding(source, name).map((value) => ({ ...when, [name]: value })),
      when,
    ])
  const said = cases.map((when) => {
    const params = Object.fromEntries(names.map((name) => [name, when[name] ?? `{${name}}`]))
    for (const [name, value] of Object.entries(when)) {
      if (value === ",") params[name] = `{${name}},…`
      if (value === ">1") params[name] = several(names.indexOf(name))
    }
    const text = names.reduce(
      (said, name, at) => said.replaceAll(several(at), `{${name}}`),
      say(params),
    )
    return { when, text: text.replaceAll("}, …", "}") }
  })
  return said.map(({ when, text }) => (Object.keys(when).length > 0 ? { when, text } : { text }))
}

export function cliSentences(): string {
  const lines = Object.entries(serverEn).flatMap(([key, say]) => {
    const name = printed.exec(key)?.[1]
    return name === undefined ? [] : [`${JSON.stringify(name)}: ${JSON.stringify(wordings(say))}`]
  })
  return `{\n${lines.sort().join(",\n")}\n}\n`
}

if (import.meta.main) writeFileSync(cliSentencesFile, cliSentences())
