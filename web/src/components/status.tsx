import type { ReactNode } from "react"

import { Badge } from "@zeabur-oss/design-system/components/badge"
import { SwapText } from "@zeabur-oss/design-system/components/swap-text"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useI18n, useT, type Translate } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { cn } from "@/lib/utils"
import { type Health, type PodFacts, type ReasonWord, type Status } from "@/model/service"

const healthBg: Record<Health, string> = {
  ok: "bg-ok",
  progress: "bg-progress",
  warn: "bg-warn",
  fail: "bg-fail",
  idle: "bg-idle",
}

export function StatusDot({ health, className }: { health: Health; className?: string }) {
  return (
    <span
      aria-hidden="true"
      className={cn(
        "inline-block size-1.75 shrink-0 rounded-full",
        health === "idle" ? "bg-transparent hairline-ring ring-idle ring-inset" : healthBg[health],
        className,
      )}
    />
  )
}

export function plainReason(t: Translate, cause: ReasonWord | null | undefined) {
  return cause ? t(`reason.${cause}`) : undefined
}

export function useStatusWord() {
  const t = useT()
  return (status: Status) => plainReason(t, status.cause) ?? t(`status.${status.word}`)
}

/** The reason and the last exit behind a status, in one line. */
function useStatusFacts() {
  const t = useT()
  const { locale } = useI18n()
  return (reason: string | undefined, pod: PodFacts | undefined): string | undefined => {
    const parts = [
      pod?.running ? t("phase.Running") : reason,
      pod && pod.restarts > 0 ? t("pod.restarts", pod.restarts) : undefined,
      pod?.running && pod.lastExit
        ? t(
            "status.lastExit",
            pod.lastExit.code,
            pod.lastExit.finished ? formatAgo(pod.lastExit.finished, locale) : "",
          )
        : undefined,
    ].filter((part): part is string => !!part)
    return parts.length > 0 ? parts.join(t("common.sep")) : undefined
  }
}

export function StatusPill({
  health,
  size = "md",
  dot = true,
  className,
  children,
}: {
  health: Health
  size?: "sm" | "md"
  dot?: boolean
  className?: string
  children: ReactNode
}) {
  return (
    <Badge variant={health} size={size === "md" ? "lg" : "sm"} className={className}>
      {dot ? <StatusDot health={health} /> : null}
      {children}
    </Badge>
  )
}

export function ServiceStatus({
  status,
  size = "md",
  counts = false,
  swap = false,
  className,
}: {
  status: Status
  size?: "sm" | "md"
  counts?: boolean
  /** Fades in a new word or count; for one service's own status, not rows that poll. */
  swap?: boolean
  className?: string
}) {
  const word = useStatusWord()
  const facts = useStatusFacts()(status.reason, status.pod)
  const count = `${status.ready}/${status.desired}`
  return (
    <FactsPill health={status.health} size={size} facts={facts} className={className}>
      {swap ? <SwapText>{word(status)}</SwapText> : word(status)}
      {counts && status.desired !== undefined && status.ready !== undefined ? (
        <span className="opacity-70">
          {swap ? <SwapText variant="number">{count}</SwapText> : count}
        </span>
      ) : null}
    </FactsPill>
  )
}

function FactsPill({
  health,
  size,
  dot,
  facts,
  className,
  children,
}: {
  health: Health
  size?: "sm" | "md"
  dot?: boolean
  facts?: string
  className?: string
  children: ReactNode
}) {
  const t = useT()
  const pill = (
    <StatusPill health={health} size={size} dot={dot} className={className}>
      {children}
      {facts ? <span className="sr-only">{`${t("common.sep")}${facts}`}</span> : null}
    </StatusPill>
  )
  if (!facts) return pill
  return (
    <Tooltip content={facts}>
      <span className="inline-flex">{pill}</span>
    </Tooltip>
  )
}

/** The state on a page's bar: a dot and its word, with the facts behind it on hover. */
export function BarState({
  health,
  word,
  facts,
}: {
  health: Health
  word: string
  facts?: string
}) {
  const state = (
    <span className="flex max-w-3/5 shrink-0 items-center gap-1.75 text-sm font-medium text-main">
      <StatusDot health={health} />
      <span role="status" className="min-w-0 truncate" title={facts ? undefined : word}>
        {word}
      </span>
      {facts ? <span className="sr-only">{facts}</span> : null}
    </span>
  )
  return facts ? <Tooltip content={facts}>{state}</Tooltip> : state
}

/** `BarState` for a service, which carries what put it in that state. */
export function ServiceBarState({ status }: { status: Status }) {
  const word = useStatusWord()
  const facts = useStatusFacts()
  return (
    <BarState health={status.health} word={word(status)} facts={facts(status.reason, status.pod)} />
  )
}
