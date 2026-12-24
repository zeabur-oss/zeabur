import { useEffect, useRef, useState } from "react"

import type { Shown } from "@/components/add/built-service"

/** `check` says whether the form may go on. When not, each field shows what is wrong with it, and
 * the first of them has the focus. */
export function useCheck(refused: boolean) {
  const form = useRef<HTMLFormElement>(null)
  const [tries, setTries] = useState(0)
  useEffect(() => {
    if (tries > 0) form.current?.querySelector<HTMLElement>("[aria-invalid=true]")?.focus()
  }, [tries])
  const check = () => {
    if (refused) setTries(tries + 1)
    return !refused
  }
  const tried = tries > 0
  const shown: Shown = (problem, text) => (tried && problem ? [text()] : [])
  return { form, tried, check, shown }
}

export type Check = ReturnType<typeof useCheck>
