import { describe, test, expect } from "bun:test"
import { readdirSync, readFileSync } from "node:fs"
import { join, resolve } from "node:path"

import { en, type Messages } from "@/i18n/en"
import { NodeIssueKind } from "@/api/zeabur"
import { zhCN } from "@/i18n/zh-CN"
import { zhTW } from "@/i18n/zh-TW"
import { cliSentences, cliSentencesFile } from "@/test/cli-sentences"
import { present } from "@/test/present"

const crates = resolve(import.meta.dir, "../../../crates")
const scopes = /^(diagnosis|gap|trace|problem|nodeIssue)\./

function files(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) =>
    entry.isDirectory() ? files(join(dir, entry.name)) : [join(dir, entry.name)],
  )
}

/** The keys the Rust code builds with a literal, and the keys the fixtures hold. */
function sentKeys() {
  const found = new Set<string>()
  const read = (dir: string, pattern: RegExp) => {
    for (const file of files(dir))
      for (const [, key] of readFileSync(file, "utf8").matchAll(pattern))
        if (key !== undefined && scopes.test(key)) found.add(key)
  }
  for (const crate of ["zeabur-modules", "zeabur-plan", "zeabur-api"])
    read(join(crates, crate, "src"), /Message::new\("([^"]+)"/g)
  for (const crate of ["zeabur-modules", "zeabur-gaps"])
    read(join(crates, crate, "fixtures"), /"?\bkey"?: *"?([\w.]+)/g)
  // `node_problem` builds its keys from a problem's name.
  for (const file of ["zeabur-gaps/src/problem.rs", "zeabur-api/src/problems.rs"])
    for (const [, name] of readFileSync(join(crates, file), "utf8").matchAll(
      /"(node(?!Name)[A-Z]\w+)"/g,
    ))
      for (const part of ["cause", "why", "fix"]) found.add(`diagnosis.${name}.${part}`)
  // `NodeIssueGroup::says` names a sentence after each kind.
  for (const kind of Object.values(NodeIssueKind)) found.add(`nodeIssue.${kind}`)
  return [...found].sort()
}

const dictionaries = { en, "zh-TW": zhTW, "zh-CN": zhCN } as Record<string, Messages>
const say = (language: string, key: string, params: Record<string, string>) =>
  (
    present(dictionaries[language], language)[`sentence.${key}` as keyof Messages] as (
      p: typeof params,
    ) => string
  )(params)

describe("server sentences", () => {
  test("every key the Rust code and fixtures send has words in every language", () => {
    const keys = sentKeys()
    expect(keys).not.toEqual([])
    const missing = keys.flatMap((key) =>
      Object.entries(dictionaries)
        .filter(([, messages]) => !(`sentence.${key}` in messages))
        .map(([language]) => `${language} ${key}`),
    )
    expect(missing).toEqual([])
  })

  test("zeaburctl prints the English sentences of this catalogue", () => {
    expect(readFileSync(cliSentencesFile, "utf8")).toBe(cliSentences())
  })

  test("the labels no replica has are one or several", () => {
    const key = "diagnosis.unreachable.cause.selectsNone"
    expect(say("en", key, { endpoint: "web", selector: "app=web" })).toBe(
      "The private address web leads nowhere, because no replica has the label app=web.",
    )
    expect(say("en", key, { endpoint: "web", selector: "app=web,tier=api" })).toBe(
      "The private address web leads nowhere, because no replica has the labels app=web, tier=api.",
    )
    expect(say("zh-TW", key, { endpoint: "web", selector: "app=web,tier=api" })).toBe(
      "沒有副本同時帶有標籤 app=web、tier=api，所以私有位址 web 沒有連到任何副本。",
    )
  })

  test("a select picks the case for the value, and none when the value is absent", () => {
    const key = "diagnosis.runFailed.why.gaveUp"
    expect(say("en", key, { exitCode: "1" })).toBe(
      "The task gave up after its retries; the last run ended with exit code 1.",
    )
    expect(say("en", key, { backoffLimit: "0", exitCode: "1" })).toBe(
      "The task doesn't retry a failed run; this one ended with exit code 1.",
    )
    expect(say("zh-TW", key, { backoffLimit: "0", exitCode: "1" })).toBe(
      "這項工作失敗後不會重試，這次的結束碼是 1。",
    )
  })

  test("a duration is in minutes when it is whole minutes, else in seconds", () => {
    const key = "diagnosis.probeFailure.why.liveness"
    const params = { periodDefault: "false", thresholdDefault: "false", threshold: "2" }
    expect(say("en", key, { ...params, period: "60", total: "120" })).toBe(
      "The cluster checks every 1 minute and restarts the container after 2 failures in a row (about 2 minutes).",
    )
    expect(say("en", key, { ...params, period: "90", total: "180" })).toContain("every 90 seconds")
    expect(say("zh-TW", key, { ...params, period: "60", total: "120" })).toBe(
      "叢集每 1 分鐘檢查一次，連續失敗 2 次（約 2 分鐘）就會重新啟動容器。",
    )
  })

  test("a list joins its items with the language's separator", () => {
    const key = "gap.danglingRoute.noService"
    const params = { kind: "Ingress", route: "shop", services: "api,web" }
    expect(say("en", key, params)).toContain("Services api, web, which don't exist")
    expect(say("zh-TW", key, params)).toContain("api、web")
  })

  test("a share is the highest of them when it is about several servers", () => {
    const key = "nodeIssue.reservedMemory"
    expect(say("en", key, { nodes: "1", percent: "169" })).toBe("169% of memory is reserved")
    expect(say("en", key, { nodes: "2", percent: "169" })).toBe("up to 169% of memory is reserved")
    expect(say("zh-TW", key, { nodes: "2", percent: "169" })).toBe("記憶體最多已保留 169%")
  })
})
