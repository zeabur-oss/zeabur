import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import { objectQuery } from "@/api/queries"
import type { Schemas } from "@/api/client"
import { FormField } from "@/components/form-field"
import { ReviewWord } from "@/components/plan/draft"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import type { PlanAsk } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import type { Translate } from "@/i18n"
import { middlewareAddress } from "@/model/domains"
import type { Service } from "@/model/service"
import { Input } from "@zeabur-oss/design-system/components/input"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"
import { Select } from "@zeabur-oss/design-system/components/select"

type Change = Schemas.Change

const HOST = /^[a-z0-9]([-a-z0-9]*[a-z0-9])?(\.[a-z0-9]([-a-z0-9]*[a-z0-9])?)+$/

/** The target of the `redirectRegex` Zeabur wrote, `replacement: https://<host>/${2}`, read from
 * the Middleware's YAML. */
function redirectOf(yaml: string | undefined): { to: string; permanent: boolean } | undefined {
  const to = /replacement:\s*["']?https:\/\/([^/"'\s]+)\//.exec(yaml ?? "")?.[1]
  return to ? { to, permanent: /permanent:\s*true/.test(yaml ?? "") } : undefined
}

type Mode = "serve" | "redirect"

interface RedirectForm {
  mode: Mode
  /** Unset until typed: the target Zeabur wrote, once it loads. */
  to?: string
  permanent?: boolean
}

function redirectProblem(t: Translate, target: string, host: string): string | undefined {
  if (!HOST.test(target)) return t("domainAccess.badTo")
  return target === host ? t("domainAccess.sameTo") : undefined
}

/** The redirect Zeabur wrote for `host`, with its target once the Middleware loads, or the error
 * that kept it from loading. */
function useExisting(project: string, route: Schemas.Route, host: string) {
  const redirect = route.redirects?.find((r) => r.host === host)
  const said = filterRedirect(redirect)
  const current = useQuery({
    ...objectQuery(project, middlewareAddress(redirect?.middleware ?? "")),
    enabled: redirect !== undefined && !said,
  })
  if (!redirect) return undefined
  if (said) return { ...said, error: undefined }
  return { ...redirectOf(current.data?.yaml), error: current.error ?? undefined }
}

/** An HTTPRoute's redirect is a filter of the route, which the document already has. */
function filterRedirect(redirect: Schemas.RouteMiddleware | undefined) {
  if (!redirect?.to) return undefined
  return { to: redirect.to, permanent: redirect.permanent ?? true }
}

type Existing = ReturnType<typeof useExisting>

/** The form's target and kind, or the existing redirect's until they are changed. */
function resolved(form: RedirectForm, existing: Existing) {
  const shown = form.to ?? existing?.to ?? ""
  return {
    shown,
    to: shown.trim().toLowerCase(),
    permanent: form.permanent ?? existing?.permanent ?? true,
  }
}

function redirectChanges(
  route: Schemas.RouteRef,
  host: string,
  existing: Existing,
  next: { mode: Mode; to: string; permanent: boolean },
): Change[] {
  const base = { op: "redirect", route, hostname: host } as const
  if (next.mode === "serve") return existing ? [{ ...base, permanent: true }] : []
  const same = existing && next.to === existing.to && next.permanent === existing.permanent
  return same ? [] : [{ ...base, to: next.to, permanent: next.permanent }]
}

/** Send one domain to another. A password and an allow list belong to the whole Ingress, so they
 * are in its own drawer (ingress-access.tsx). */
export interface DomainDrawerProps {
  project: string
  service: Service
  route: Schemas.Route
  host: string
  /** The page's planner: on a service the changes wait in its draft. */
  plan: (ask: PlanAsk) => boolean
  onClose: () => void
}

/** What the form changes, and what is wrong with it. A redirect that cannot be read is not
 * changed: replacing it unseen could lose its target. */
function redirectPlan(
  t: Translate,
  route: Schemas.Route,
  host: string,
  existing: Existing,
  form: RedirectForm,
) {
  const target = { mode: form.mode, ...resolved(form, existing) }
  const routeRef = { kind: route.origin.kind as Schemas.RouteKind, name: route.name }
  return {
    target,
    problem: target.mode === "redirect" ? redirectProblem(t, target.to, host) : undefined,
    changes: existing?.error ? [] : redirectChanges(routeRef, host, existing, target),
  }
}

export default function DomainAccessDrawer({
  project,
  service,
  route,
  host,
  plan,
  onClose,
}: DomainDrawerProps) {
  const t = useT()
  const existing = useExisting(project, route, host)
  const [form, setForm] = useState<RedirectForm>(() => ({
    mode: existing ? "redirect" : "serve",
  }))
  const [tried, setTried] = useState(false)
  const { target, problem, changes } = redirectPlan(t, route, host, existing, form)
  const others = route.hostnames.filter((h) => h !== host)
  const nothing = tried && changes.length === 0
  const review = () => {
    setTried(true)
    if (problem || changes.length === 0) return
    plan({
      title: t("domainAccess.planTitle", host),
      service: { kind: service.kind, name: service.name },
      changes,
    })
    onClose()
  }
  return (
    <FormDrawer
      onClose={onClose}
      title={t("domainAccess.title", host)}
      description={t("domainAccess.lead")}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={review}
          note={nothing ? t("domainAccess.nothing") : undefined}
          label={<ReviewWord />}
        />
      }
    >
      <ReviewForm onReview={review}>
        {existing?.error ? (
          <Problem error={existing.error} what={t("refused.see", t("domainAccess.theRedirect"))} />
        ) : (
          <RedirectFields
            service={service}
            host={host}
            others={others}
            form={form}
            onChange={setForm}
            shownTo={target.shown}
            permanent={target.permanent}
            moves={route.origin.kind === "HTTPRoute" ? others : []}
            errors={tried && problem ? [problem] : []}
          />
        )}
      </ReviewForm>
    </FormDrawer>
  )
}

function RedirectFields({
  service,
  host,
  others,
  form,
  onChange,
  shownTo,
  permanent,
  moves,
  errors,
}: {
  service: Service
  host: string
  others: string[]
  form: RedirectForm
  onChange: (form: RedirectForm) => void
  shownTo: string
  permanent: boolean
  /** The other domains of an HTTPRoute, which keep the route when this one redirects. */
  moves: string[]
  errors: string[]
}) {
  const t = useT()
  return (
    <fieldset className="flex flex-col gap-3">
      <legend className="mb-1.5 text-sm font-medium">{t("domainAccess.goes", host)}</legend>
      <RadioGroup
        value={form.mode}
        onValueChange={(value) => onChange({ ...form, mode: value as Mode })}
      >
        <RadioOption value="serve" label={t("domainAccess.serve", service.name)} />
        <RadioOption value="redirect" label={t("domainAccess.redirect")} />
      </RadioGroup>
      {form.mode === "redirect" ? (
        <div className="flex flex-col gap-4">
          {moves.length > 0 ? (
            <p className="type-meta text-muted-foreground">
              {t("domainAccess.gatewayMoves", t("common.list", moves))}
            </p>
          ) : null}
          <FormField label={t("domainAccess.to")} hint={t("domainAccess.toHint")} errors={errors}>
            <Input
              size="sm"
              mono
              value={shownTo}
              placeholder={others[0] ?? "example.com"}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => onChange({ ...form, to: event.target.value })}
            />
          </FormField>
          <FormField label={t("domainAccess.kind")} hint={t("domainAccess.permanentHint")}>
            <Select
              size="sm"
              value={permanent ? "permanent" : "temporary"}
              onValueChange={(value) => onChange({ ...form, permanent: value === "permanent" })}
              items={[
                { value: "permanent", label: t("domainAccess.permanent") },
                { value: "temporary", label: t("domainAccess.temporary") },
              ]}
            />
          </FormField>
        </div>
      ) : null}
    </fieldset>
  )
}
