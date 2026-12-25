// A command as a person types it, one line of words with shell quotes, and as Kubernetes holds it,
// a list of arguments (https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_02).

const quoted = (word: string) =>
  /^[\w./:=@-]+$/.test(word) ? word : `'${word.replace(/'/g, `'\\''`)}'`

export const joinWords = (words: readonly string[]) => words.map(quoted).join(" ")

/** The arguments of `line`; `undefined` while a quote is not closed. */
export function splitWords(line: string): string[] | undefined {
  const words: string[] = []
  let word: string | undefined
  let quote = ""
  for (let i = 0; i < line.length; i++) {
    const char = line.charAt(i)
    const next = line.charAt(i + 1)
    if (char === "\\" && next && (!quote || (quote === '"' && '"\\$`\n'.includes(next)))) {
      if (next !== "\n") word = (word ?? "") + next
      i++
    } else if (char === quote) {
      quote = ""
    } else if (!quote && (char === '"' || char === "'")) {
      quote = char
      word ??= ""
    } else if (!quote && /\s/.test(char)) {
      if (word !== undefined) words.push(word)
      word = undefined
    } else {
      word = (word ?? "") + char
    }
  }
  if (quote) return undefined
  return word === undefined ? words : [...words, word]
}
