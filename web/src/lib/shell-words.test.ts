import { expect, test } from "bun:test"

import { joinWords, splitWords } from "@/lib/shell-words"

test("a command shown as one line reads back as the same arguments", () => {
  for (const words of [
    ["pg_isready", "-q"],
    ["sh", "-c", "a && b"],
    ["sh", "-c", `test "$(cat '/tmp/my file')" = ok`],
    ["sh", "-c", "set -e\n  curl -f http://localhost/\n"],
    ["grep", "\\d+", "", "/tmp/ready"],
  ])
    expect(splitWords(joinWords(words))).toEqual(words)
})

test("a command is read as a shell reads its quotes and backslashes", () => {
  expect(splitWords('  sh  -c "a && b" ')).toEqual(["sh", "-c", "a && b"])
  expect(splitWords(String.raw`cat /tmp/my\ file "say \"hi\" \d"`)).toEqual([
    "cat",
    "/tmp/my file",
    String.raw`say "hi" \d`,
  ])
  expect(splitWords("curl \\\n  -f")).toEqual(["curl", "-f"])
  expect(splitWords(" ")).toEqual([])
  expect(splitWords("sh -c 'a && b")).toBeUndefined()
})
