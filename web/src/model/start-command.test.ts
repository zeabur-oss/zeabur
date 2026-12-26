import { expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import {
  briefStart,
  sameStart,
  startCommand,
  startDiff,
  startText,
  unclosed,
} from "@/model/start-command"

const program = (command: string[], args: string[] = []): Schemas.StartCommand => ({
  type: "program",
  command,
  args,
})

test("a command opened in the form and saved is the same command", () => {
  const commands: Schemas.StartCommand[] = [
    { type: "shell", line: 'echo $HOME $(date +%F) $(PORT) "it\'s"\n\nexec node .\n' },
    program(["node", "server.js"]),
    program([], ["--port=$(PORT)", "$HOME", "$(date +%F)", "", "it's", 'say "hi"', "a\nb"]),
    program(["/bin/sh", "-c"], ["echo $(date) $$ && true"]),
  ]
  for (const command of commands) expect(startCommand(startText(command))).toEqual(command)
})

test("a variable's value in an argument needs no quotes", () => {
  expect(startText(program(["/web"], ["--port=$(PORT)", "$(HOST)"])).args).toBe(
    "--port=$(PORT) $(HOST)",
  )
})

test("fields left empty are the image's own command", () => {
  expect(startCommand(startText(undefined))).toBeUndefined()
  expect(startCommand({ ...startText(undefined), line: " \n" })).toBeUndefined()
  expect(startCommand({ ...startText(program(["/web"])), program: "" })).toBeUndefined()
})

test("only the chosen form counts, and the text of the other stays", () => {
  const text = { ...startText({ type: "shell", line: "npm start" }), program: "node '" }
  expect(unclosed(text)).toEqual({ program: false, args: false })
  expect(startCommand(text)).toEqual({ type: "shell", line: "npm start" })
  expect(unclosed({ ...text, type: "program" })).toEqual({ program: true, args: false })
})

test("other spaces and quotes around the same words are no change", () => {
  const before = startText(program(["node", "server.js"]))
  expect(sameStart(before, { ...before, program: ' node  "server.js" ' })).toBe(true)
  expect(sameStart(before, { ...before, program: "node other.js" })).toBe(false)
  expect(sameStart(before, startText({ type: "shell", line: "node server.js" }))).toBe(false)
})

test("a sentence has the first line of a script, cut short", () => {
  expect(briefStart({ type: "shell", line: "npm start\n" })).toBe("npm start")
  expect(briefStart({ type: "shell", line: "set -e\nnpm start" })).toBe("set -e…")
  expect(briefStart(program(["a".repeat(80)]))).toBe(`${"a".repeat(60)}…`)
})

test("a review shows the lines that change, and in which field a program's words are", () => {
  const shell = (line: string): Schemas.StartCommand => ({ type: "shell", line })
  const shown = (before?: Schemas.StartCommand, after?: Schemas.StartCommand) =>
    startDiff(before, after, (field, words) => `${field}: ${words}`).map(
      (line) => line && `${line.kind} ${line.text}`,
    )
  expect(shown(shell("set -e\nnpm start"), shell("set -e\nnode ."))).toEqual([
    "same set -e",
    "remove npm start",
    "add node .",
  ])
  expect(shown(shell("npm start"), undefined)).toEqual(["remove npm start"])
  expect(shown(shell("npm start"), program([]))).toEqual(["remove npm start"])
  expect(shown(shell("npm start"), program(["npm", "start"]))).toEqual([
    "remove npm start",
    "add program: npm start",
  ])
  expect(shown(program(["node"], ["server.js"]), program(["node", "server.js"]))).toEqual([
    "remove program: node",
    "remove args: server.js",
    "add program: node server.js",
  ])
})
