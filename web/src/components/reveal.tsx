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
  const [secret, setSecret] = useState<{
    pending?: boolean
    values?: Schemas.RevealedSecret["values"]
    problem?: ProblemBody
  }>()
  const reveal = async () => {
    setSecret({ pending: true })
    try {
      const answer = await zeabur.revealSecret(project, name, { cache: "no-store" })
      setSecret({ values: answer.values })
    } catch (error) {
      setSecret({ problem: toProblem(error) })
    }
  }
  return { secret, reveal, hide: () => setSecret(undefined), revealGate }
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
