// What the forms of a new and an existing API token share.
import type { ReactNode } from "react"

import { ProjectPicker, type Chosen } from "@/components/members/access"
import { FormField } from "@/components/form-field"
import { StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { formatAgo, formatDate, formatTime } from "@/lib/format"
import { expired, LIFETIMES, type ApiToken } from "@/model/api-tokens"
import { Select } from "@zeabur-oss/design-system/components/select"

/** When a token ends, or ended; nothing when kube-apiserver's answer was not recorded. */
export function TokenExpiry({
  token: { expiresAt },
  short,
}: {
  token: ApiToken
  /** Only the date, with the time on hover. */
  short?: boolean
}) {
  const { t, locale } = useI18n()
  if (!expiresAt) return <span>—</span>
  const late = expired(expiresAt, Date.now())
  const exact = formatTime(expiresAt, locale)
  return (
    <span className="flex items-start gap-2">
      <span className="flex h-5 shrink-0 items-center max-md:h-4">
        <StatusDot health={late ? "warn" : "ok"} />
      </span>
      <time dateTime={expiresAt} title={exact}>
        {late
          ? t("apiTokens.expired", short ? formatDate(expiresAt, locale) : exact)
          : t("members.expires", formatAgo(expiresAt, locale))}
      </time>
    </span>
  )
}

export function TokenProjects({
  chosen,
  onChosen,
  held = [],
  none,
}: {
  chosen: Chosen
  onChosen: (chosen: Chosen) => void
  held?: string[]
  /** What it means to choose no project. */
  none: ReactNode
}) {
  const t = useT()
  return (
    <fieldset className="flex min-w-0 flex-col gap-3 text-sm">
      <legend className="mb-1 font-medium">{t("roles.legend")}</legend>
      <p className="type-meta text-secondary">{t("apiTokens.projectsHint")}</p>
      <ProjectPicker chosen={chosen} onChosen={onChosen} held={held} none={none} />
    </fieldset>
  )
}

export function Lifetime({
  value,
  onChange,
}: {
  value: number
  onChange: (seconds: number) => void
}) {
  const t = useT()
  return (
    <FormField label={t("apiTokens.lifetime")} hint={t("apiTokens.lifetimeHint")}>
      <Select
        size="sm"
        className="w-full"
        items={LIFETIMES.map((seconds) => ({
          value: String(seconds),
          label: t("apiTokens.lasts", seconds),
        }))}
        value={String(value)}
        onValueChange={(next) => onChange(Number(next))}
      />
    </FormField>
  )
}
