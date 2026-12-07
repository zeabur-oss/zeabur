import { useQuery } from "@tanstack/react-query"
import { useId, useState } from "react"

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
import {
  allowOf,
  badAddresses,
  problemOf,
  sourceRangeOf,
  type Allowed,
  type AllowForm,
} from "@/model/ip-limits"
import type { Service } from "@/model/service"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Label } from "@zeabur-oss/design-system/components/label"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { Switch } from "@zeabur-oss/design-system/components/switch"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

type Change = Schemas.Change

interface PasswordForm {
  on: boolean
  /** A password already set stays until Change is chosen. */
  changing: boolean
  username: string
  password: string
}

const passwordFormOf = (on: boolean): PasswordForm => ({
  on,
  changing: !on,
  username: "",
  password: "",
})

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

function passwordChanges(
  route: Schemas.RouteRef,
  form: PasswordForm,
  protectedNow: boolean,
): Change[] {
  if (form.on && form.changing)
    return [{ op: "basicAuth", route, user: { username: form.username, password: form.password } }]
  return !form.on && protectedNow ? [{ op: "basicAuth", route }] : []
}

function useAllowed(project: string, route: Schemas.Route): Allowed {
  const middleware = route.ipAllow?.middleware
  const current = useQuery({
    ...objectQuery(project, middlewareAddress(middleware ?? "")),
    enabled: middleware !== undefined,
  })
  if (!middleware) return { is: "known", cidrs: [] }
  if (current.isError) return { is: "unknown", error: current.error }
  return current.data ? { is: "known", cidrs: sourceRangeOf(current.data.yaml) } : { is: "loading" }
}

function allowProblem(t: Translate, on: boolean, cidrs: string[]) {
  const problem = problemOf("in", on, cidrs)
  if (!problem) return undefined
  return problem === "none" ? t("ip.needOne") : t("ip.bad", badAddresses(cidrs).join(", "))
}

/** Ask for a password, or let in only some addresses, on every domain of one Ingress that
 * Traefik serves. Both are Middlewares of the Ingress, so they belong to it, not to one domain. */
export default function IngressAccessDrawer({
  project,
  service,
  route,
  plan,
  onClose,
}: {
  project: string
  service: Service
  route: Schemas.Route
  /** The page's planner: on a service the changes wait in its draft. */
  plan: (ask: PlanAsk) => boolean
  onClose: () => void
}) {
  const t = useT()
  const allowed = useAllowed(project, route)
  const [allowForm, setAllowForm] = useState<AllowForm>({})
  const allow = allowOf({ name: route.name, listed: route.ipAllow != null }, allowed, allowForm)
  const protectedNow = route.basicAuth != null
  const [password, setPassword] = useState(() => passwordFormOf(protectedNow))
  const [tried, setTried] = useState(false)
  const routeRef = { kind: route.origin.kind as Schemas.RouteKind, name: route.name }
  const problems = {
    ...(password.on && password.changing ? userProblems(t, password) : {}),
    allow: allowed.is === "known" ? allowProblem(t, allow.on, allow.cidrs) : undefined,
  }
  const changes = [...passwordChanges(routeRef, password, protectedNow), ...allow.changes]
  const nothing = tried && changes.length === 0
  const review = () => {
    setTried(true)
    if (Object.values(problems).some(Boolean) || changes.length === 0) return
    plan({
      title: t("ingressAccess.planTitle", route.name),
      service: { kind: service.kind, name: service.name },
      changes,
    })
    onClose()
  }
  const shown = (message?: string) => (tried && message ? [message] : [])
  const hosts = route.hostnames
  return (
    <FormDrawer
      onClose={onClose}
      title={t("ingressAccess.title", route.name)}
      description={
        hosts.length > 0
          ? t("ingressAccess.lead", t("common.list", hosts))
          : t("ingressAccess.leadNoHost")
      }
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
        <PasswordFields
          form={password}
          onChange={setPassword}
          errors={{ username: shown(problems.username), password: shown(problems.password) }}
        />
        {allowed.is === "unknown" ? (
          <div className="flex flex-col gap-2" data-testid="domain-allow">
            <p className="text-sm font-medium">{t("domainAccess.allow")}</p>
            <Problem error={allowed.error} what={t("refused.see", t("ingressAccess.theList"))} />
          </div>
        ) : allowed.is === "loading" ? (
          <Skeleton className="h-16" />
        ) : (
          <AllowFields
            on={allow.on}
            text={allow.text}
            onChange={(next) => setAllowForm((was) => ({ ...was, ...next }))}
            errors={shown(problems.allow)}
          />
        )}
      </ReviewForm>
    </FormDrawer>
  )
}

function PasswordFields({
  form,
  onChange,
  errors,
}: {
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
      <p className="type-meta text-muted-foreground">{t("domainAccess.passwordHint")}</p>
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
  on,
  text,
  onChange,
  errors,
}: {
  on: boolean
  text: string
  onChange: (next: AllowForm) => void
  errors: string[]
}) {
  const t = useT()
  const id = useId()
  return (
    <fieldset className="flex flex-col gap-3" data-testid="domain-allow">
      <legend className="sr-only">{t("domainAccess.allow")}</legend>
      <div className="flex items-center gap-2">
        <Switch id={id} size="sm" checked={on} onCheckedChange={(next) => onChange({ on: next })} />
        <Label htmlFor={id}>{t("domainAccess.allow")}</Label>
      </div>
      <p className="type-meta text-muted-foreground">{t("ip.in.note")}</p>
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
