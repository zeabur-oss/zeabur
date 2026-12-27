import { Facts, Fact } from "@zeabur-oss/design-system/components/facts"
import type { ReactNode } from "react"
import WarningCircleIcon from "~icons/ph/warning-circle"

import { ApiError, toProblem, type Problem as ProblemBody, type Schemas } from "@/api/client"
import { Ago } from "@/components/bits"
import { Effects } from "@/components/effects"
import { isRefusal, permission, Refused } from "@/components/refused"
import { Alert, AlertDescription, AlertTitle } from "@zeabur-oss/design-system/components/alert"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { useI18n, useT } from "@/i18n"
import { effectsOf } from "@/model/effects"
import { isKind, problemText } from "@/model/problem"

export function Problem({
  error,
  problem,
  what,
  action,
}: {
  error?: unknown
  problem?: ProblemBody
  what?: string
  action?: ReactNode
}) {
  const body = problem ?? toProblem(error)
  const retryAfter = error instanceof ApiError ? error.retryAfter : undefined
  const said = isRefusal(body) ? (
    <Refused refusal={body} what={what} />
  ) : (
    <Failure problem={body} retryAfter={retryAfter} action={action} />
  )
  if (!effectsOf(body)) return said
  return (
    <div className="flex flex-col gap-3">
      {said}
      <Effects problem={body} />
    </div>
  )
}

function Failure({
  problem: body,
  retryAfter,
  action,
}: {
  problem: ProblemBody
  retryAfter?: number
  action?: ReactNode
}) {
  const t = useT()
  const { locale } = useI18n()
  const text = problemText(t, locale, body)
  const fix = !retryAfter
    ? text.fix
    : t("common.sentences", [text.fix, t("problem.retryAfter", retryAfter)])
  const status = body.kubernetes ?? undefined
  // The sentence is often kube-apiserver's own message; say it once.
  const folded = text.folded.filter((sentence) => sentence !== status?.message)
  const rows: RawRow[] = [
    ...(body.denied
      ? [
          [
            t("refused.missing"),
            permission(body.denied.verb, body.denied.resource, body.denied.group),
          ] as const,
        ]
      : []),
    ...(folded.length > 0 ? [[t("problem.detail"), folded.join(" "), "en"] as const] : []),
    ...(status
      ? [
          [t("problem.code"), String(status.code)] as const,
          [t("problem.reason"), status.reason] as const,
          [t("problem.message"), status.message] as const,
        ]
      : []),
  ]
  // The problem's type names a page that explains its rule (RFC 9457, section 3.1.1).
  const page = isKind(body.kind) && body.type.startsWith("/problems/") ? body.type : undefined
  return (
    <Alert variant="destructive" role="alert">
      <WarningCircleIcon aria-hidden="true" />
      <AlertTitle>{text.headline}</AlertTitle>
      <AlertDescription>
        <Layers
          why={text.why}
          whyLang={text.whyInEnglish ? "en" : undefined}
          quote={text.quote}
          fix={fix}
          action={action}
          evidence={body.evidence}
          fields={body.fields}
        >
          {rows.length > 0 || page ? (
            <>
              <Raw rows={rows} />
              {page ? (
                <a
                  href={page}
                  target="_blank"
                  rel="noopener"
                  className="w-fit text-xs text-main underline underline-offset-2"
                >
                  {t("problem.about")}
                  <span className="sr-only"> {t("common.newTab")}</span>
                </a>
              ) : null}
            </>
          ) : null}
        </Layers>
      </AlertDescription>
    </Alert>
  )
}

export function Layers({
  why,
  whyLang,
  quote,
  also,
  fix,
  fixLead,
  action,
  evidence,
  fields,
  lastSeen,
  children,
}: {
  why?: string
  whyLang?: string
  quote?: string
  /** What else the problem takes down, said where its cause is. */
  also?: ReactNode
  fix: string
  /** Who must act, when it is not the reader, in place of "What to do". */
  fixLead?: string
  action?: ReactNode
  evidence?: Schemas.Evidence[]
  fields?: Schemas.StatusCause[]
  lastSeen?: string | null
  children?: ReactNode
}) {
  const t = useT()
  const proof = (evidence?.length ?? 0) + (fields?.length ?? 0) > 0
  return (
    <div className="flex flex-col gap-1.5">
      {why ? (
        <div className="text-secondary" lang={whyLang}>
          {why}
        </div>
      ) : null}
      {quote ? (
        <blockquote className="border-l-2 pl-3 text-main" lang="en" translate="no">
          {quote}
        </blockquote>
      ) : null}
      {also}
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        <div className="min-w-0 flex-1 basis-60 text-main">
          <span className="font-medium">
            {fixLead ?? `${t("problem.whatToDo")}${t("common.colon")}`}
          </span>
          {fix}
        </div>
        {action}
      </div>
      {proof ? (
        <Fold
          label={t("diagnosis.evidence")}
          extra={lastSeen ? <Ago iso={lastSeen} className="ml-1.5" /> : null}
        >
          <Evidence evidence={evidence ?? []} fields={fields ?? []} />
        </Fold>
      ) : null}
      {children ? (
        <Fold label={t("problem.raw")}>
          <div className="flex flex-col gap-2">{children}</div>
        </Fold>
      ) : null}
    </div>
  )
}

function Fold({
  label,
  extra,
  children,
}: {
  label: string
  extra?: ReactNode
  children: ReactNode
}) {
  return (
    <Collapsible>
      <CollapsibleTrigger variant="disclosure">
        {label}
        {extra}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className="pt-1.5 pb-0.5">{children}</div>
      </CollapsibleContent>
    </Collapsible>
  )
}

function origin(o: Schemas.ObjectReference): string {
  return [`${o.kind}/${o.name}`, o.fieldPath].filter(Boolean).join(" ")
}

function Evidence({
  evidence,
  fields,
}: {
  evidence: Schemas.Evidence[]
  fields: Schemas.StatusCause[]
}) {
  return (
    <Facts>
      {evidence.map((e) => (
        <Fact
          key={origin(e)}
          label={
            <span className="text-main" translate="no">
              {e.value ?? "—"}
            </span>
          }
        >
          <span className="break-all text-secondary" translate="no">
            {origin(e)}
          </span>
        </Fact>
      ))}
      {fields.map((f) => (
        <Fact
          key={f.field}
          data-field={f.field}
          label={
            <span className="text-main" translate="no">
              {f.field}
            </span>
          }
        >
          <span className="break-words text-secondary" lang="en" translate="no">
            {f.message ?? f.reason}
          </span>
        </Fact>
      ))}
    </Facts>
  )
}

/** Label, raw value, and the value's language when it is not the page's. */
export type RawRow = readonly [string, string] | readonly [string, string, string]

export function Raw({ rows }: { rows: readonly RawRow[] }) {
  if (rows.length === 0) return null
  return (
    <Facts>
      {rows.map(([label, value, lang]) => (
        <Fact key={label} label={<span className="text-secondary">{label}</span>}>
          <span className="break-words" lang={lang} translate="no">
            {value}
          </span>
        </Fact>
      ))}
    </Facts>
  )
}
