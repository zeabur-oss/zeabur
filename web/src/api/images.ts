import { answer } from "@/api/client"
import { REQUEST_HEADERS } from "@/auth/session"

/** The largest image shown in the page. */
const LARGEST = 5 * 1024 * 1024

const types: Record<string, string> = {
  avif: "image/avif",
  gif: "image/gif",
  ico: "image/x-icon",
  jpeg: "image/jpeg",
  jpg: "image/jpeg",
  png: "image/png",
  webp: "image/webp",
}

/** The type of an image small enough to show, by its name. */
export const imageType = (name: string, size: number): string | undefined =>
  size > 0 && size <= LARGEST ? types[name.split(".").at(-1)?.toLowerCase() ?? ""] : undefined

/** An image's bytes as a `data:` URL, which the page's policy lets it show. */
export async function readImage(url: string, type: string, signal: AbortSignal): Promise<string> {
  const response = await fetch(url, { headers: REQUEST_HEADERS, signal })
  if (!response.ok) return await answer<never>(response)
  const image = new Blob([await response.arrayBuffer()], { type })
  return await new Promise((resolve, reject) => {
    const read = new FileReader()
    read.onload = () => resolve(typeof read.result === "string" ? read.result : "")
    read.onerror = () => reject(read.error ?? new Error("The image was not read."))
    read.readAsDataURL(image)
  })
}
