// What a container runs in place of its image's own command, as the forms edit it. The server reads
// and writes the container's `command` and `args`; a program and its arguments are shown here as
// words with shell quotes.
import type { Schemas } from "@/api/client"
import { diffLines, hunks, type DiffLine } from "@/lib/diff"
import { joinContainerWords, splitWords } from "@/lib/shell-words"

type StartCommand = Schemas.StartCommand

/** The fields of both forms. The one that `type` names counts. */
export interface StartText {
  type: StartCommand["type"]
  line: string
  program: string
  args: string
}

export const noCommand = { line: "", program: "", args: "" }

export function startText(command: StartCommand | null | undefined): StartText {
  if (command?.type === "program")
    return {
      ...noCommand,
      type: "program",
      program: joinContainerWords(command.command ?? []),
      args: joinContainerWords(command.args ?? []),
    }
  return { ...noCommand, type: "shell", line: command?.line ?? "" }
}

/** The command the fields name; `undefined` for the image's own. */
export function startCommand(text: StartText): StartCommand | undefined {
  if (text.type === "shell")
    return text.line.trim() ? { type: "shell", line: text.line } : undefined
  const command = splitWords(text.program) ?? []
  const args = splitWords(text.args) ?? []
  return command.length + args.length > 0 ? { type: "program", command, args } : undefined
}

/** The command as a new service takes it, left out for the image's own. */
export function startField(text: StartText): { startCommand?: StartCommand } {
  const command = startCommand(text)
  return command ? { startCommand: command } : {}
}

/** Whether a quote is left open in a field that counts. */
export const unclosed = ({ type, program, args }: StartText) => ({
  program: type === "program" && splitWords(program) === undefined,
  args: type === "program" && splitWords(args) === undefined,
})

export const startInvalid = (text: StartText) => Object.values(unclosed(text)).some(Boolean)

export const sameStart = (a: StartText, b: StartText) =>
  JSON.stringify(startCommand(a)) === JSON.stringify(startCommand(b))

/** The command as one text to read. */
export const startWords = (command: StartCommand) =>
  command.type === "shell"
    ? command.line
    : joinContainerWords([...(command.command ?? []), ...(command.args ?? [])])

/** The command as part of a sentence: its first line, cut short. */
export function briefStart(command: StartCommand, limit = 60): string {
  const words = startWords(command).trim()
  const first = (words.split("\n")[0] ?? "").trimEnd()
  const short = first.length > limit ? first.slice(0, limit).trimEnd() : first
  return short === words ? words : `${short}…`
}

/** What of the container the command sets. */
export function startForm(command?: StartCommand | null): "own" | "shell" | "program" | "args" {
  if (!command || !startWords(command).trim()) return "own"
  if (command.type === "shell") return "shell"
  return command.command?.length ? "program" : "args"
}

/** The lines that differ, as `hunks` gives them. A program and its arguments have a line each, which
 * `named` starts with the field's name: a word that moves from one to the other changes what runs. */
export function startDiff(
  before: StartCommand | null | undefined,
  after: StartCommand | null | undefined,
  named: (field: "program" | "args", words: string) => string,
): (DiffLine | null)[] {
  const text = (command?: StartCommand | null) => {
    if (command?.type !== "program") return command?.line ?? ""
    const lines = [
      command.command?.length ? named("program", joinContainerWords(command.command)) : "",
      command.args?.length ? named("args", joinContainerWords(command.args)) : "",
    ]
    return lines.filter(Boolean).join("\n")
  }
  return hunks(diffLines(text(before), text(after)))
}
