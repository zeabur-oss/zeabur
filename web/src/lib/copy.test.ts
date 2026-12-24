import { afterEach, describe, expect, mock, test } from "bun:test"

import { copyText, refusedCopy } from "@/lib/copy"

const clipboard = (writeText?: (text: string) => Promise<void>) =>
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: writeText && { writeText },
  })

afterEach(() => {
  Reflect.deleteProperty(navigator, "clipboard")
  refusedCopy.set(null)
})

describe("copying", () => {
  test("says it copied only when the browser did", async () => {
    clipboard(async () => {})
    const onCopied = mock()
    await copyText("text", onCopied)
    expect(onCopied).toHaveBeenCalledTimes(1)
    expect(refusedCopy.get()).toBe(null)
  })

  test("a refused copy, or a page without a clipboard, hands the text to the person", async () => {
    const onCopied = mock()
    clipboard(() => Promise.reject(new DOMException("denied", "NotAllowedError")))
    await copyText("refused", onCopied)
    expect(refusedCopy.get()?.text).toBe("refused")
    clipboard()
    await copyText("insecure", onCopied)
    expect(refusedCopy.get()?.text).toBe("insecure")
    expect(onCopied).not.toHaveBeenCalled()
  })
})
