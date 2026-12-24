import { imageProblem } from "@/model/image-service"

export interface Pasted {
  what: "git" | "image"
  /** What the form starts with. */
  start: string
}

const GIT_URL = /^(?:(?:https?|ssh):\/\/|[\w.-]+@[\w.-]+:)\S+$/
const GIT_WITHOUT_SCHEME =
  /^(?:(?:www\.)?(?:github|gitlab)\.com\/[^\s/]+\/\S+|[\w.-]+\.[a-z]+\/\S+\.git)$/i

/** A repository's address or an image in the search box; nothing for words. An image is known by
 * its registry, owner, tag or digest: `redis` alone is a word. */
export function pasted(text: string): Pasted | undefined {
  const value = text.trim()
  if (GIT_URL.test(value)) return { what: "git", start: value }
  if (GIT_WITHOUT_SCHEME.test(value)) return { what: "git", start: `https://${value}` }
  if (/[/:@]/.test(value) && !imageProblem(value)) return { what: "image", start: value }
  return undefined
}
