import { useQuery } from "@tanstack/react-query"
import { useId, useState } from "react"

import { objectQuery } from "@/api/queries"
import type { Schemas } from "@/api/client"
import { FormField } from "@/components/form-field"
import { ReviewWord } from "@/components/plan/draft"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import type { PlanAsk } from "@/components/plan/planner"
import { useT } from "@/i18n"
import type { Translate } from "@/i18n"
import {
  allowChange,
  badAddresses,
  isUnchanged,
  problemOf,
  sourceRangeOf,
  splitAddresses,
} from "@/model/ip-limits"
import type { Service } from "@/model/service"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Label } from "@zeabur-oss/design-system/components/label"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Switch } from "@zeabur-oss/design-system/components/switch"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

type Change = Schemas.Change

const HOST = /^[a-z0-9]([-a-z0-9]*[a-z0-9])?(\.[a-z0-9]([-a-z0-9]*[a-z0-9])?)+$/

/** The target of the `redirectRegex` Zeabur wrote, `replacement: https://<host>/${2}`, read from
 * the Middleware's YAML. */
function redirectOf(yaml: string | undefined): { to: string; permanent: boolean } | undefined {
  const to = /replacement:\s*["']?https:\/\/([^/"'\s]+)\//.exec(yaml ?? "")?.[1]
  return to ? { to, permanent: /permanent:\s*true/.test(yaml ?? "") } : undefined
}

const middlewareAddress = (name: string) => ({
  group: "traefik.io",
  version: "v1alpha1",
  resource: "middlewares",
  name,
})

type Mode = "serve" | "redirect"

interface RedirectForm {
  mode: Mode
  /** Unset until typed: the target Zeabur wrote, once it loads. */
  to?: string
  permanent?: boolean
}

interface PasswordForm {
  on: boolean
  /** A password already set stays until Change is chosen. */
  changing: boolean
  username: string
  password: string
}

function redirectProblem(t: Translate, target: string, host: string): string | undefined {
  if (!HOST.test(target)) return t("domainAccess.badTo")
  return target === host ? t("domainAccess.sameTo") : undefined
}

/** Traefik reads `user:hash` lines; bcrypt reads at most 72 bytes. */
function userProblems(t: Translate, form: PasswordForm) {
  return {
    username: /^[^\s:]+$/.test(form.username) ? undefined : t("domainAccess.badUser"),
    password:
      form.password.length < 8 || new TextEncoder().encode(form.password).length > 72
        ? t("domainAccess.badPassword")
        : undefined,
  }
}

/** The redirect Zeabur wrote for `host`, with its target once the Middleware loads. */
function useExisting(project: string, route: Schemas.Route, host: string | undefined) {
  const redirect = host === undefined ? undefined : route.redirects?.find((r) => r.host === host)
  const said = filterRedirect(redirect)
  const current = useQuery({
    ...objectQuery(project, middlewareAddress(redirect?.middleware ?? "")),
    enabled: redirect !== undefined && !said,
  })
  const was = said ?? redirectOf(current.data?.yaml)
  return redirect && { middleware: redirect.middleware, to: was?.to, permanent: was?.permanent }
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

function passwordChanges(
  route: Schemas.RouteRef,
  form: PasswordForm,
  protectedNow: boolean,
): Change[] {
  if (form.on && form.changing)
    return [{ op: "basicAuth", route, user: { username: form.username, password: form.password } }]
  return !form.on && protectedNow ? [{ op: "basicAuth", route }] : []
}

interface AllowForm {
  /** Unset until changed: whether the Ingress has a list now. */
  on?: boolean
  /** Unset until typed: the list the Ingress has, once it loads. */
  text?: string
}

/** The addresses the Ingress lets through now, `undefined` while they load. */
function useAllowed(project: string, route: Schemas.Route): string[] | undefined {
  const middleware = route.ipAllow?.middleware
  const current = useQuery({
    ...objectQuery(project, middlewareAddress(middleware ?? "")),
    enabled: middleware !== undefined,
  })
  if (!middleware) return []
  return current.data ? sourceRangeOf(current.data.yaml) : undefined
}

/** The allow list of a Traefik Ingress as the form has it, the change it asks for, and a way to
 * change the form. */
function useAllow(project: string, route: Schemas.Route, traefik: boolean) {
  const allowed = useAllowed(project, route)
  const [form, setForm] = useState<AllowForm>({})
  const shown = traefik && route.origin.kind !== "HTTPRoute"
  const allow = allowOf(route, allowed, form)
  const change = (next: AllowForm) => setForm((was) => ({ ...was, ...next }))
  return shown
    ? { ...allow, shown, change, lead: "domainAccess.leadAllow" as const }
    : { ...allow, shown, change, changes: [], on: false, lead: "domainAccess.lead" as const }
}

type Allow = ReturnType<typeof useAllow>

/** The allow list as the form has it, and the change it asks for. */
function allowOf(route: Schemas.Route, allowed: string[] | undefined, form: AllowForm) {
  const was = { on: route.ipAllow != null, cidrs: allowed ?? [] }
  const on = form.on ?? was.on
  const text = form.text ?? was.cidrs.join("\n")
  const cidrs = splitAddresses(text)
  // While the list loads, nothing typed means nothing changes.
  const same = (allowed === undefined && form.text === undefined) || isUnchanged(was, on, cidrs)
  return {
    on,
    text,
    cidrs,
    changes: on === was.on && same ? [] : [allowChange(route.name, on, cidrs)],
  }
}

function allowProblem(t: Translate, on: boolean, cidrs: string[]) {
  const problem = problemOf("in", on, cidrs)
  if (!problem) return undefined
  return problem === "none" ? t("ip.needOne") : t("ip.bad", badAddresses(cidrs).join(", "))
}

function problemsOf(
  t: Translate,
  host: string,
  redirect: { mode: Mode; to: string },
  password: PasswordForm,
  allow: { on: boolean; cidrs: string[] },
) {
  return {
    to: redirect.mode === "redirect" ? redirectProblem(t, redirect.to, host) : undefined,
    ...(password.on && password.changing ? userProblems(t, password) : {}),
    allow: allowProblem(t, allow.on, allow.cidrs),
  }
}

/** Redirect one domain of an Ingress, or ask for a password or allow only some addresses on all
 * of its domains. */
export interface DomainDrawerProps {
  project: string
  service: Service
  route: Schemas.Route
  /** Absent for a rule without a host: only the Ingress's own settings, with no redirect. */
  host?: string
  /** Whether Traefik serves the route, which an allow list needs. */
  traefik?: boolean
  /** The page's planner: on a service the changes wait in its draft. */
  plan: (ask: PlanAsk) => boolean
  onClose: () => void
}

export default function DomainAccessDrawer({
  project,
  service,
  route,
  host,
  traefik,
  plan,
  onClose,
}: DomainDrawerProps) {
  const t = useT()
  const existing = useExisting(project, route, host)
  const allow = useAllow(project, route, Boolean(traefik))
  const [redirectForm, setRedirectForm] = useState<RedirectForm>(() => ({
    mode: existing ? "redirect" : "serve",
  }))
  const target = { mode: redirectForm.mode, ...resolved(redirectForm, existing) }
  const protectedNow = route.basicAuth != null
  const [passwordForm, setPasswordForm] = useState(() => passwordFormOf(protectedNow))
  const [tried, setTried] = useState(false)
  const gateway = route.origin.kind === "HTTPRoute"
  const routeRef = { kind: route.origin.kind as Schemas.RouteKind, name: route.name }
  const workload = { kind: service.kind, name: service.name }
  const others = route.hostnames.filter((h) => h !== host)
  const named = host ?? route.name

  const password = passwordOf(passwordForm, gateway)
  const problems = problemsOf(t, named, target, password, allow)
  const changes = [
    ...(host === undefined ? [] : redirectChanges(routeRef, host, existing, target)),
    ...passwordChanges(routeRef, password, protectedNow),
    ...allow.changes,
  ]
  const nothing = tried && changes.length === 0
  const review = () => {
    setTried(true)
    if (Object.values(problems).some(Boolean) || changes.length === 0) return
    plan({ title: t("domainAccess.planTitle", named), service: workload, changes })
    onClose()
  }
  const shown = shownOnceTried(tried)
  return (
    <FormDrawer
      onClose={onClose}
      title={t("domainAccess.title", named)}
      description={t(allow.lead)}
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
        {host === undefined ? null : (
          <RedirectFields
            service={service}
            host={host}
            others={others}
            form={redirectForm}
            onChange={setRedirectForm}
            shownTo={target.shown}
            permanent={target.permanent}
            moves={gateway && others.length > 0 ? others : []}
            errors={shown(problems.to)}
          />
        )}
        {gateway ? (
          <GatewayAccess />
        ) : (
          <PasswordFields
            others={others}
            form={passwordForm}
            onChange={setPasswordForm}
            errors={{ username: shown(problems.username), password: shown(problems.password) }}
          />
        )}
        <AllowFields allow={allow} others={others} errors={shown(problems.allow)} />
      </ReviewForm>
    </FormDrawer>
  )
}

const passwordFormOf = (on: boolean): PasswordForm => ({
  on,
  changing: !on,
  username: "",
  password: "",
})

/** An HTTPRoute has no password to set or remove. */
const passwordOf = (form: PasswordForm, gateway: boolean) =>
  gateway ? { ...form, on: false } : form

/** A form's errors show only after the first try to review. */
const shownOnceTried = (tried: boolean) => (message?: string) => (tried && message ? [message] : [])

/** Gateway API has no password filter; a redirect is the route's own filter. */
function GatewayAccess() {
  const t = useT()
  return <p className="type-meta text-muted-foreground">{t("domainAccess.gatewayNoPassword")}</p>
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

function PasswordFields({
  others,
  form,
  onChange,
  errors,
}: {
  others: string[]
  form: PasswordForm
  onChange: (form: PasswordForm) => void
  errors: { username: string[]; password: string[] }
}) {
  const t = useT()
  const id = useId()
  return (
    <fieldset className="flex flex-col gap-3">
      <legend className="sr-only">{t("domainAccess.password")}</legend>
      <div className="flex items-center gap-2">
        <Switch
          id={id}
          size="sm"
          checked={form.on}
          onCheckedChange={(on) => onChange({ ...form, on })}
        />
        <Label htmlFor={id}>{t("domainAccess.password")}</Label>
      </div>
      <p className="type-meta text-muted-foreground">
        {t("domainAccess.passwordHint")}
        {others.length > 0 ? ` ${t("domainAccess.passwordShared", t("common.list", others))}` : ""}
      </p>
      {form.on && !form.changing ? (
        <div className="flex flex-wrap items-center gap-2">
          <span className="type-meta text-muted-foreground">{t("domainAccess.passwordSet")}</span>
          <Button variant="outline" size="xs" onClick={() => onChange({ ...form, changing: true })}>
            {t("domainAccess.change")}
          </Button>
        </div>
      ) : null}
      {form.on && form.changing ? (
        <div className="grid gap-4 sm:grid-cols-2">
          <FormField label={t("domainAccess.username")} errors={errors.username}>
            <Input
              size="sm"
              value={form.username}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => onChange({ ...form, username: event.target.value })}
            />
          </FormField>
          <FormField label={t("domainAccess.newPassword")} errors={errors.password}>
            <Input
              size="sm"
              type="password"
              value={form.password}
              autoComplete="new-password"
              onChange={(event) => onChange({ ...form, password: event.target.value })}
            />
          </FormField>
        </div>
      ) : null}
    </fieldset>
  )
}

/** Only some addresses may open the domains of the Ingress. */
function AllowFields({
  allow,
  others,
  errors,
}: {
  allow: Allow
  others: string[]
  errors: string[]
}) {
  const t = useT()
  const id = useId()
  const { on, text, change: onChange } = allow
  if (!allow.shown) return null
  return (
    <fieldset className="flex flex-col gap-3" data-testid="domain-allow">
      <legend className="sr-only">{t("domainAccess.allow")}</legend>
      <div className="flex items-center gap-2">
        <Switch id={id} size="sm" checked={on} onCheckedChange={(next) => onChange({ on: next })} />
        <Label htmlFor={id}>{t("domainAccess.allow")}</Label>
      </div>
      <p className="type-meta text-muted-foreground">
        {t("ip.in.note")}
        {others.length > 0 ? ` ${t("domainAccess.allowShared", t("common.list", others))}` : ""}
      </p>
      {on ? (
        <FormField label={t("ip.addresses")} hint={t("ip.in.hint")} errors={errors}>
          <Textarea
            mono
            rows={4}
            value={text}
            placeholder={"203.0.113.0/24\n198.51.100.7"}
            spellCheck={false}
            onChange={(event) => onChange({ text: event.target.value })}
          />
        </FormField>
      ) : null}
    </fieldset>
  )
}
