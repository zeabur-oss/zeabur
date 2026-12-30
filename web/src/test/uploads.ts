// Answers for the tests of uploads, in place of the server.

interface Asked {
  method: string
  url: URL
  body: string
}

interface Answer {
  status?: number
  json?: unknown
  text?: string
  /** The connection is lost. */
  lost?: boolean
}

const browser = { XMLHttpRequest: globalThis.XMLHttpRequest, fetch: globalThis.fetch }

export const restore = () => void Object.assign(globalThis, browser)

/** Gives `answers` to the next requests, in turn, and keeps what was asked. */
export function answering(answers: Answer[]): Asked[] {
  const asked: Asked[] = []
  const next = async (method: string, url: string, body?: unknown) => {
    const text = body instanceof Blob ? await body.text() : typeof body === "string" ? body : ""
    asked.push({ method, url: new URL(url, "http://zeabur.test"), body: text })
    const answer = answers.shift()
    if (!answer) throw new Error(`No answer for ${method} ${url}`)
    return answer
  }
  const textOf = ({ json, text }: Answer) =>
    text ?? (json === undefined ? "" : JSON.stringify(json))
  class Fake {
    upload: { onprogress?: (event: { loaded: number }) => void } = {}
    status = 0
    responseText = ""
    onload?: () => void
    onerror?: () => void
    #to = ["", ""] as [string, string]
    open(method: string, url: string) {
      this.#to = [method, url]
    }
    setRequestHeader() {}
    send(body: Blob) {
      void next(...this.#to, body).then((answer) => {
        if (answer.lost) return this.onerror?.()
        this.upload.onprogress?.({ loaded: body.size })
        this.status = answer.status ?? 200
        this.responseText = textOf(answer)
        this.onload?.()
      })
    }
  }
  const fetch = async (url: string, init: RequestInit = {}) => {
    const answer = await next(init.method ?? "GET", url, init.body)
    if (answer.lost) throw new TypeError("Failed to fetch")
    const status = answer.status ?? 200
    return new Response(status === 204 ? null : textOf(answer), {
      status,
      headers: { "content-type": "application/json" },
    })
  }
  Object.assign(globalThis, { XMLHttpRequest: Fake, fetch })
  return asked
}
