import { afterAll, expect, test } from "bun:test"
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"

const dir = mkdtempSync(join(tmpdir(), "reads-"))
afterAll(() => rmSync(dir, { recursive: true, force: true }))
const config = join(dir, ".oxlintrc.json")
writeFileSync(
  config,
  JSON.stringify({
    jsPlugins: [resolve(import.meta.dir, "no-late-error.js")],
    rules: { "reads/no-late-error": "error" },
  }),
)

let count = 0
async function lint(body: string): Promise<string> {
  const file = join(dir, `case-${count++}.tsx`)
  writeFileSync(file, `function Page() {\n${body}\n}`)
  const run = Bun.spawn(["bunx", "oxlint", "-c", config, file], {
    cwd: resolve(import.meta.dir, ".."),
    stdout: "pipe",
  })
  return await new Response(run.stdout).text()
}

test.each([
  "const read = useQuery(q); if (read.isError) return <Problem />",
  "const read = useQuery(q); if (read.error) { return <Problem /> }",
  "const { data, error } = useQuery(q); if (error) return <Problem />",
  "const list = useInfiniteQuery(q); return list.isError || refused ? <Problem /> : <List />",
])("an error in place of the data is reported: %s", async (body) => {
  expect(await lint(body)).toContain("reads(no-late-error)")
})

test.each([
  "const read = useQuery(q); if (isUnread(read)) return <Problem error={read.error} />",
  "const { data, error } = useQuery(q); if (!data) return <Problem error={error} />",
  "const save = useMutation(m); return save.isError ? <Problem /> : null",
  "const plan = useQuery(q); return plan.isError ? <Problem /> : <Review />",
  "const read = useQuery(q); const complete = !read.isError; return <List complete={complete} />",
])("what keeps the data, a write and a plan are not: %s", async (body) => {
  expect(await lint(body)).not.toContain("reads(no-late-error)")
})
