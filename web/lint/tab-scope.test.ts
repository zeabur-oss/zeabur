import { afterAll, describe, expect, test } from "bun:test"
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"

const plugin = resolve(import.meta.dir, "tab-scope.js")
const dir = mkdtempSync(join(tmpdir(), "tab-scope-"))
afterAll(() => rmSync(dir, { recursive: true, force: true }))

writeFileSync(
  join(dir, ".oxlintrc.json"),
  JSON.stringify({ jsPlugins: [plugin], rules: { "scope/tab-data": "error" } }),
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

describe("scope/tab-data", () => {
  test.each(["{projectQuery as read}", "{ backupsQuery }", "* as queries"])(
    "rejects %s",
    async (spec) => {
      expect(await lint(`import ${spec} from "@/api/queries"`)).toContain("Select the tab")
    },
  )
  test.each([
    'const { projectQuery } = await import("@/api/queries")',
    "const queries = import(`../../api/queries.ts`)",
    'import { projectGitHubAppQuery as read } from "@/api/github-app"',
    'const github = import("@/api/github-app")',
    'import { databasesQuery } from "@/api/queries"',
    'import { objectStorageQuery } from "@/api/queries"',
  ])("rejects %s", async (source) => {
    expect(await lint(source)).toContain("Select the tab")
  })
  test("allows scoped GitHub queries", async () => {
    expect(
      await lint('import { gitHubAppQuery, grantPlanQuery } from "@/api/github-app"'),
    ).not.toContain("Select the tab")
  })
  test("allows a single claim and a tab selector", async () => {
    expect(
      await lint(
        'import { volumeRestoresQuery } from "@/api/queries"; import { useTasks } from "@/routes/tab-data"',
      ),
    ).not.toContain("Select the tab")
  })
})
