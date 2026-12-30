// The server's `title`, `detail` and `fix` are English (RFC 9457, for other clients); `detail` is
// folded unless it is the only place that says what went wrong.
import { ApiError, type Problem, type Schemas } from "@/api/client"
import { inServerLanguage, writeSentence, type Locale, type Translate } from "@/i18n"
import { fixes } from "@/i18n/en-fixes"
import { resourceOf } from "@/lib/status"

type Kind = Schemas.Kind

const kinds = [
  "bad-request",
  "unauthenticated",
  "signed-out",
  "forbidden",
  "quota-exceeded",
  "policy-denied",
  "not-found",
  "log-unavailable",
  "conflict",
  "already-exists",
  "expired",
  "changed",
  "managed",
  "system-namespace",
  "invalid",
  "refused",
  "too-many-requests",
  "unavailable",
  "internal",
  "cluster-error",
] as const satisfies Kind[]

const known = new Set<string>(kinds)

/** Kinds whose `detail` says what no key does yet. */
const detailExplains = new Set<string>([
  "bad-request",
  "invalid",
  "refused",
  "conflict",
  "managed",
  "internal",
  "cluster-error",
] satisfies Kind[])

export interface ProblemText {
  headline: string
  why?: string
  whyInEnglish?: boolean
  /** A policy's answer, quoted verbatim. */
  quote?: string
  fix: string
  folded: string[]
}

export function isKind(kind: string): kind is Kind {
  return known.has(kind)
}

/** A problem as read: its kind may be newer than this build knows. */
type ReadProblem = Omit<Problem, "kind"> & { kind: string }

function explainsInDetail({ kind, denied }: ReadProblem): boolean {
  return detailExplains.has(kind) || (kind === "forbidden" && denied === undefined)
}

/** Whether the refusal has a headline and a fix of its own: they say what `detail` says. */
function saysItself({ kind, summary, fixKey }: ReadProblem, headline?: string): boolean {
  return headline !== undefined && summary.key !== `problem.summary.${kind}` && !!fixKey
}

export function problemText(t: Translate, locale: Locale, problem: ReadProblem): ProblemText {
  const kind = problem.kind
  // A problem made in this page, or a kind newer than this build.
  if (!isKind(kind) || !problem.type.startsWith("/problems/"))
    return {
      headline:
        (problem.type === "about:blank" ? writeSentence(t, problem.summary) : undefined) ??
        problem.title,
      why: problem.detail,
      whyInEnglish: !inServerLanguage(locale),
      fix: (problem.fixKey ? writeSentence(t, problem.fixKey) : undefined) ?? problem.fix,
      folded: [],
    }
  const own = writeSentence(t, problem.summary)
  const headline = own ?? writeSentence(t, { key: `problem.summary.${kind}` })
  const keyedWhy = problem.why ? writeSentence(t, problem.why) : undefined
  const detailShown = !keyedWhy && !saysItself(problem, own) && explainsInDetail(problem)
  // An unkeyed fix is English only: shown in English, else folded.
  const ownFix = !problem.fixKey && problem.fix !== fixes[`problem.fix.${kind}`]
  const keyedFix = problem.fixKey ? writeSentence(t, problem.fixKey) : undefined
  const fix =
    keyedFix ?? (ownFix && inServerLanguage(locale) ? problem.fix : t(`problem.fix.${kind}`))
  const quote = kind === "policy-denied" ? problem.why?.params?.message : undefined
  return {
    headline: headline ?? t(`problem.title.${kind}`),
    why: keyedWhy ?? (detailShown ? problem.detail : undefined),
    whyInEnglish: !keyedWhy && detailShown && !inServerLanguage(locale),
    quote: quote || undefined,
    fix,
    folded: [
      ...(detailShown ? [] : [problem.detail]),
      ...(ownFix && !inServerLanguage(locale) ? [problem.fix] : []),
    ].filter(Boolean),
  }
}

/** A cause about `path`, a field inside it, or the object it is in. */
export function refusedField(
  fields: readonly Schemas.StatusCause[],
  path: string,
): string | undefined {
  const within = (inner: string, outer: string) =>
    inner === outer || inner.startsWith(`${outer}.`) || inner.startsWith(`${outer}[`)
  const cause = fields.find((f) => within(f.field ?? "", path) || within(path, f.field ?? ""))
  return cause ? (cause.message ?? cause.reason ?? cause.field ?? "") : undefined
}

/**
 * Zeabur's own 403s ("only from the Zeabur page", "a plan made by someone else") carry no
 * kube-apiserver answer and stay errors; quota and policy refusals are not about rights.
 */
export function isRefusal(problem: Problem): boolean {
  return problem.kind === "forbidden" && Boolean(problem.kubernetes || problem.denied)
}

/** Why some of a list is not known: a part of the read got no answer. A refusal is an answer. */
export function noAnswer(read: { errors: Schemas.Status[] } | undefined): Error | undefined {
  const status = read?.errors.find((e) => e.code >= 500)
  if (!status) return undefined
  return new ApiError(status.code, {
    type: "/problems/cluster-error",
    kind: "cluster-error",
    title: "The cluster couldn't complete the request",
    status: status.code,
    summary: { key: "problem.summary.cluster-error", params: { name: resourceOf(status) } },
    detail: status.message,
    fix: fixes["problem.fix.cluster-error"],
    kubernetes: status,
  })
}
