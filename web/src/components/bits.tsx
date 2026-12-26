import type { ReactElement, ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"
import CheckIcon from "~icons/ph/check"
import CopyIcon from "~icons/ph/copy"
import InfoIcon from "~icons/ph/info"

import { GateTip } from "@/components/gate"
import type { Gate } from "@/components/gate"
import { Button } from "@zeabur-oss/design-system/components/button"
import { ToggleGroup, ToggleGroupItem } from "@zeabur-oss/design-system/components/toggle-group"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useI18n, useT } from "@/i18n"
import { capitalized, formatAgo, formatDayTime, formatTime } from "@/lib/format"
import { useCopied } from "@/lib/copy"
import { cn } from "@/lib/utils"

export function Panel({
  title,
  action,
  children,
  className,
  bodyClassName,
  id,
}: {
  title: ReactNode
  action?: ReactNode
  children: ReactNode
  className?: string
  bodyClassName?: string
  id?: string
}) {
  return (
    <section
      aria-labelledby={id}
      className={cn(
        "flex min-w-0 flex-col overflow-hidden rounded-xl border border-v2-border bg-card",
        className,
      )}
    >
      <header className="flex min-h-12 flex-wrap items-center gap-2 border-b border-v2-border px-5 py-2">
        <h2 id={id} className="max-w-full shrink-0 truncate text-sm font-medium">
          {title}
        </h2>
        <div className="ml-auto flex flex-wrap items-center gap-1.5">{action}</div>
      </header>
      <div className={cn("flex-1 px-5 py-4", bodyClassName)}>{children}</div>
    </section>
  )
}

export function Ago({ iso, className }: { iso?: string | null; className?: string }) {
  const { locale } = useI18n()
  if (!iso) return <span className={className}>—</span>
  return (
    <Tooltip content={formatTime(iso, locale)}>
      <time dateTime={iso} className={cn("whitespace-nowrap", className)}>
        {formatAgo(iso, locale)}
      </time>
    </Tooltip>
  )
}

/** A time by its day, with the date and time zone on hover. */
export function DayTime({ iso }: { iso: string }) {
  const { locale } = useI18n()
  return (
    <Tooltip content={formatTime(iso, locale)}>
      <time dateTime={iso}>{capitalized(formatDayTime(iso, locale))}</time>
    </Tooltip>
  )
}

export function CopyButton({
  value,
  of,
  className,
}: {
  /** The text, or how to get it when the person asks for it. */
  value: string | (() => Promise<string | undefined>)
  /** Named to a screen reader, where a page has several of these. */
  of?: string
  className?: string
}) {
  const t = useT()
  const { copied, copy } = useCopied()
  const label = copied ? t("common.copied") : t("common.copy")
  const text = async () => (typeof value === "string" ? value : await value())
  return (
    <Button
      variant="muted"
      size="icon-xs"
      className={className}
      onClick={(event) => {
        event.stopPropagation()
        void text().then((found) => (found === undefined ? undefined : copy(found)))
      }}
      aria-label={of ? `${label} ${of}` : label}
      title={label}
    >
      {copied ? <CheckIcon aria-hidden="true" /> : <CopyIcon aria-hidden="true" />}
    </Button>
  )
}

export function Hint({
  children,
  label,
  icon: Icon = InfoIcon,
}: {
  children: ReactNode
  label: string
  icon?: typeof InfoIcon
}) {
  return (
    <Tooltip content={children}>
      <button
        type="button"
        aria-label={label}
        className="inline-flex size-4 shrink-0 cursor-help hit-area items-center justify-center rounded-md align-glyph-middle text-muted-foreground hover:text-foreground"
      >
        <Icon className="size-3.5" aria-hidden="true" />
      </button>
    </Tooltip>
  )
}

export interface HistogramBucket {
  error: number
  warning: number
  normal: number
}

export function Histogram({
  buckets,
  className,
  height = "h-12",
  labels,
}: {
  buckets: HistogramBucket[]
  className?: string
  height?: string
  labels?: [string, string]
}) {
  // A few lines a bucket stay short bars, so a quiet, even stream does not fill the chart.
  const max = Math.max(4, ...buckets.map((b) => b.error + b.warning + b.normal))
  return (
    <div className={cn("flex flex-col gap-1", className)} aria-hidden="true">
      <div className={cn("flex items-end gap-0.75", height)}>
        {buckets.map((bucket, i) => {
          const total = bucket.error + bucket.warning + bucket.normal
          return (
            // oxlint-disable-next-line react/no-array-index-key -- buckets are positional
            <div key={i} className="flex h-full min-w-0 flex-1 flex-col justify-end">
              {total === 0 ? (
                <div className="h-px w-full bg-border" />
              ) : (
                <div
                  className="flex h-(--bar) w-full flex-col overflow-hidden rounded-xs"
                  style={{ "--bar": `${Math.max(8, (total / max) * 100)}%` }}
                >
                  <div className="grow-(--grow) bg-fail/85" style={{ "--grow": bucket.error }} />
                  <div className="grow-(--grow) bg-warn/85" style={{ "--grow": bucket.warning }} />
                  <div
                    className="grow-(--grow) bg-foreground/20"
                    style={{ "--grow": bucket.normal }}
                  />
                </div>
              )}
            </div>
          )
        })}
      </div>
      {labels ? (
        <div className="flex justify-between type-nano text-muted-foreground tabular-nums">
          <span>{labels[0]}</span>
          <span>{labels[1]}</span>
        </div>
      ) : null}
    </div>
  )
}

export function Segmented<T extends string>({
  value,
  options,
  onChange,
  label,
}: {
  value: T
  options: { value: T; label: ReactNode }[]
  onChange: (value: T) => void
  label: string
}) {
  return (
    <ToggleGroup
      aria-label={label}
      value={[value]}
      onValueChange={(next) => {
        // Pressing the chosen segment again would clear the group; a switch keeps its choice.
        const choice = options.find((option) => option.value === next[0])
        if (choice) onChange(choice.value)
      }}
      variant="segmented"
      spacing={0}
      className="shrink-0"
    >
      {options.map((option) => (
        <ToggleGroupItem key={option.value} value={option.value} size="sm" className="h-6.5">
          {option.label}
        </ToggleGroupItem>
      ))}
    </ToggleGroup>
  )
}

/** A control another tool owns, or the person's role cannot use, disabled, with why in a
 * tooltip. */
export function ManagedTip({
  tool,
  gate,
  children,
}: {
  tool?: string
  gate?: Gate
  children: ReactElement
}) {
  const t = useT()
  if (!tool) return gate ? <GateTip gate={gate}>{children}</GateTip> : children
  return (
    <Tooltip content={t("ops.managedEdit", tool)}>
      <span>{children}</span>
    </Tooltip>
  )
}

/** A shell command to copy. */
export function Command({ text }: { text: string }) {
  return (
    <div className="relative min-w-0 rounded-lg border bg-muted/30">
      <CopyButton value={text} className="absolute top-2 right-2" />
      <CommandText text={text} className="pr-12" />
    </div>
  )
}

/** A shell command in full, where another control copies it. */
export function CommandText({ text, className }: { text: string; className?: string }) {
  return (
    <pre
      className={cn("p-3 font-mono text-xs leading-5 wrap-anywhere whitespace-pre-wrap", className)}
      translate="no"
    >
      {text}
    </pre>
  )
}

/** A small link-like button to the rest of something, such as another tab. */
export function More({ onClick, children }: { onClick: () => void; children: ReactNode }) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="flex shrink-0 items-center gap-0.5 rounded text-xs font-medium whitespace-nowrap text-secondary hover:text-main"
    >
      {children}
      <CaretRightIcon className="size-3.5" aria-hidden="true" />
    </button>
  )
}
