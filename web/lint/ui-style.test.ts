import { afterAll, describe, expect, test } from "bun:test"
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"

const plugin = resolve(import.meta.dir, "ui-style.js")
const dir = mkdtempSync(join(tmpdir(), "ui-style-"))
afterAll(() => rmSync(dir, { recursive: true, force: true }))

writeFileSync(
  join(dir, ".oxlintrc.json"),
  JSON.stringify({
    jsPlugins: [plugin],
    rules: {
      "ui/no-banned-class": "error",
      "ui/no-kube-heading": "error",
      "ui/no-middle-dot": "error",
      "ui/no-translation-key-suffix": "error",
    },
  }),
)

let count = 0
async function lint(source: string): Promise<string> {
  const file = join(dir, `case-${count++}.tsx`)
  writeFileSync(file, source)
  const run = Bun.spawn(["bunx", "oxlint", "-c", join(dir, ".oxlintrc.json"), file], {
    cwd: resolve(import.meta.dir, ".."),
    stdout: "pipe",
    stderr: "pipe",
  })
  const out = await new Response(run.stdout).text()
  await run.exited
  return out
}

describe("ui/no-banned-class", () => {
  test.each([
    ['<div className="p-2 uppercase" />', "uppercase"],
    ['<div className="md:tracking-widest" />', "tracking-widest"],
    ['<div className="!backdrop-blur-sm" />', "backdrop-blur-sm"],
    ['cn("a", { "bg-gradient-to-r": on })', "bg-gradient-to-r"],
    ["cva(`flex\n  tracking-wider`)", "tracking-wider"],
    ['<div className="focus-visible:ring-2" />', "focus-visible:ring-2"],
    ['<div className="focus:outline-none" />', "focus:outline-none"],
    ['<Icon weight="duotone" />', "duotone"],
    ['(() => { const a = "uppercase"; const c = a; return <div className={c} /> })()', "uppercase"],
    [
      "(() => { const a = { uppercase: on }; const c = { ...a }; return <div className={cn(c)} /> })()",
      "uppercase",
    ],
    ["cn({ uppercase: on })", "uppercase"],
    ["(() => { const c = { uppercase: on }; return <div className={cn(c)} /> })()", "uppercase"],
    [
      '[() => { const c = "uppercase"; return <div className={c} /> }, () => { const c = "flex"; return <div className={c} /> }]',
      "uppercase",
    ],
    ['(() => { const c = "uppercase"; return <div className={c} /> })()', "uppercase"],
    [
      '(() => { const c = { a: "backdrop-blur" }; return <div className={cn(c.a)} /> })()',
      "backdrop-blur",
    ],
    ['<Icon weight={"duotone"} />', "duotone"],
    ['<div className="md:focus-visible:ring-2" />', "md:focus-visible:ring-2"],
    ['<div className="dark:focus:outline-none" />', "dark:focus:outline-none"],
  ])("refuses %s", async (source, token) => {
    expect(
      await lint(
        `export const x = ${source.startsWith("cn") || source.startsWith("cva") ? source : `(${source})`}`,
      ),
    ).toContain(token)
  })

  test("does not read another scope's constant", async () => {
    const out = await lint(
      'export const x = [() => { const c = "uppercase"; return c }, () => { const c = "flex"; return <div className={c} /> }]',
    )
    expect(out).not.toContain("banned style")
  })

  test("passes a clean tree and unrelated strings", async () => {
    const out = await lint(
      'export const x = <div className="flex outline-none focus-visible:underline" title="uppercase" />',
    )
    expect(out).not.toContain("banned style")
  })
})

describe("ui/no-kube-heading", () => {
  test("refuses kube= on Panel and Section", async () => {
    expect(await lint('export const x = <Panel kube="Ingress" />')).toContain("Kubernetes kind")
    expect(await lint('export const x = <Section kube="Ingress" />')).toContain("Kubernetes kind")
  })

  test("passes other elements", async () => {
    expect(await lint('export const x = <Row kube="Ingress" />')).not.toContain("Kubernetes kind")
  })
})

describe("ui/no-middle-dot", () => {
  const dot = String.fromCharCode(0xb7)
  test.each([
    `export const x = "A ${dot} B"`,
    `export const x = \`A ${dot} \${1}\``,
    `export const x = <p>A ${dot} B</p>`,
  ])("refuses %s", async (source) => {
    expect(await lint(source)).toContain("middle dot")
  })

  test("skips comments", async () => {
    expect(await lint(`// A ${dot} B\nexport const x = 1`)).not.toContain("middle dot")
  })
})

describe("ui/no-translation-key-suffix", () => {
  test.each([
    'key.endsWith(".cpu")',
    'translationKey.endsWith(".cpu")',
    'diagnosis.fix.key.endsWith(".privileged")',
    "diagnosis?.cause.key.endsWith(`.noReadyEndpoints`)",
    '(() => { const cause = diagnosis.cause.key; return cause.endsWith(".memory") })()',
  ])("refuses %s", async (source) => {
    expect(await lint(`export const x = ${source}`)).toContain("translation key")
  })

  test("allows file, host and resource paths, storage prefixes and complete keys", async () => {
    const out = await lint(`export const x = [
      file.name.endsWith(".json"),
      files[key].endsWith(".json"),
      host.endsWith(".svc"),
      field.path.endsWith(".cpu"),
      object.key.endsWith("/"),
      diagnosis.cause.key === "diagnosis.cause.cpu",
    ]`)
    expect(out).not.toContain("translation key")
  })
})
