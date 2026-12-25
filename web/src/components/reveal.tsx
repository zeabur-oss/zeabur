import { useState } from "react"
import EyeIcon from "~icons/ph/eye"
import EyeSlashIcon from "~icons/ph/eye-slash"

import { toProblem, type Problem as ProblemBody, type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { CopyText } from "@/components/copy-text"
import { GateTip, useGate } from "@/components/gate"
import { useT } from "@/i18n"
import { Button } from "@zeabur-oss/design-system/components/button"

/** A Secret's values, read as the person only when they ask. */
export function useReveal(project: string, name: string) {
  const revealGate = useGate(project, "readSecrets")
  const of = `${project}/${name}`
  // Kept with the Secret it is of, so another one never shows its values.
  const [kept, setKept] = useState<{
    of: string
    pending?: boolean
    values?: Schemas.RevealedSecret["values"]
    problem?: ProblemBody
  }>()
  const secret = kept?.of === of ? kept : undefined
  /** The values without showing them, such as to copy one; undefined when they do not read. */
  const read = async () => {
    if (secret?.values) return secret.values
    try {
      return (await zeabur.revealSecret(project, name, { cache: "no-store" })).values
    } catch (error) {
      setKept({ of, problem: toProblem(error) })
      return undefined
    }
  }
  const reveal = async () => {
    setKept({ of, pending: true })
    const values = await read()
    if (values) setKept({ of, values })
  }
  return { secret, read, reveal, hide: () => setKept(undefined), revealGate }
}

export const Mono = ({ text }: { text: string }) => (
  <span className="min-w-0 truncate type-mono" translate="no">
    {text}
  </span>
)

export interface RevealProps {
  value: string | undefined
  reveal: ReturnType<typeof useReveal>
}

/** The value, hidden until the person reveals it. */
export function RevealValue({ value, reveal: { secret, reveal, hide, revealGate } }: RevealProps) {
  const t = useT()
  return (
    <>
      <Mono text={value ?? "••••••••"} />
      {value !== undefined ? (
        <>
          <CopyText value={() => value} label={t("common.copy")} />
          <Button variant="ghost" size="xs" onClick={hide}>
            <EyeSlashIcon aria-hidden="true" data-icon="inline-start" />
            {t("db.hide")}
          </Button>
        </>
      ) : (
        <GateTip gate={revealGate}>
          <Button variant="ghost" size="xs" loading={secret?.pending} onClick={() => void reveal()}>
            <EyeIcon aria-hidden="true" data-icon="inline-start" />
            {t("db.reveal")}
          </Button>
        </GateTip>
      )}
    </>
  )
}
