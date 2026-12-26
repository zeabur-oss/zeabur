// A command as a person types it, one line of words with shell quotes, and as Kubernetes holds it,
// a list of arguments (https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_02).

const join = (words: readonly string[], plain: RegExp) =>
  words.map((word) => (plain.test(word) ? word : `'${word.replace(/'/g, `'\\''`)}'`)).join(" ")

/** One line that a shell runs as exactly these words. */
export const joinWords = (words: readonly string[]) => join(words, /^[\w./:=@-]+$/)

/** One line to read and edit a container's `command` or `args`, where `$(NAME)` stands for a
 * variable's value and has no quotes. Not for a shell, which would run NAME. */
export const joinContainerWords = (words: readonly string[]) =>
  join(words, /^(?:[\w./:=@-]|\$\([A-Za-z_]\w*\))+$/)

// The next piece of a line: space, an escape, a quoted string, a quote left open or plain text.
const piece = /(\s+)|\\([\s\S])|'([^']*)'|"((?:\\[\s\S]|[^\\"])*)"|(['"])|[^\s'"\\]+|\\/g

/** Between double quotes, a backslash escapes only these; before a line break, both go. */
const unescaped = (text: string) =>
  text.replace(/\\([\\"$`\n])/g, (_, char: string) => (char === "\n" ? "" : char))

/** The arguments of `line`; `undefined` while a quote is not closed. */
export function splitWords(line: string): string[] | undefined {
  const words: string[] = []
  let word: string | undefined
  for (const [plain, space, escaped, single, double, open] of line.matchAll(piece)) {
    if (open) return undefined
    if (space) {
      if (word !== undefined) words.push(word)
      word = undefined
    } else if (escaped !== "\n") {
      const quoted = double === undefined ? single : unescaped(double)
      word = (word ?? "") + (escaped ?? quoted ?? plain)
    }
  }
  return word === undefined ? words : [...words, word]
}
