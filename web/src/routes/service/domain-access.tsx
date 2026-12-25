import { useState } from "react"

import type { Schemas } from "@/api/client"
import { FormField } from "@/components/form-field"
import { Problem } from "@/components/problem"
import { useT, type Translate } from "@/i18n"
import { isGateway } from "@/model/domains"
import {
  DomainDrawer,
  otherHosts,
  routeRef,
  useReview,
  type DomainDrawerProps,
} from "@/routes/service/domain-drawer"
import { useRedirect } from "@/routes/service/domain-reads"
import { Input } from "@zeabur-oss/design-system/components/input"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

const HOST = /^[a-z0-9]([-a-z0-9]*[a-z0-9])?(\.[a-z0-9]([-a-z0-9]*[a-z0-9])?)+$/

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

type Existing = ReturnType<typeof useRedirect>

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
): Schemas.Change[] {
  const base = { op: "redirect", route, hostname: host } as const
  if (next.mode === "serve") return existing ? [{ ...base, permanent: true }] : []
  const same = existing && next.to === existing.to && next.permanent === existing.permanent
  return same ? [] : [{ ...base, to: next.to, permanent: next.permanent }]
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
  return {
    target,
    problem: target.mode === "redirect" ? redirectProblem(t, target.to, host) : undefined,
    changes: existing?.error ? [] : redirectChanges(routeRef(route), host, existing, target),
  }
}

/** Send one domain to another. */
export default function DomainRedirectDrawer(props: DomainDrawerProps) {
  const { project, route, host = "" } = props
  const t = useT()
  const existing = useRedirect(project, route, host)
  const [form, setForm] = useState<RedirectForm>(() => ({ mode: existing ? "redirect" : "serve" }))
  const { target, problem, changes } = redirectPlan(t, route, host, existing, form)
  const { tried, drawer } = useReview(props, {
    title: t("domainAccess.planTitle", host),
    changes,
    wrong: problem !== undefined,
  })
  const others = otherHosts(props)
  if (existing?.error)
    return (
      <DomainDrawer title={t("domainPage.redirect")} {...drawer}>
        <Problem error={existing.error} what={t("refused.see", t("domainAccess.theRedirect"))} />
      </DomainDrawer>
    )
  return (
    <DomainDrawer title={t("domainPage.redirect")} {...drawer}>
      <RadioGroup
        aria-label={t("domainAccess.goes", host)}
        value={form.mode}
        onValueChange={(value) => setForm({ ...form, mode: value as Mode })}
      >
        <RadioOption value="serve" label={t("domainAccess.serve")} />
        <RadioOption
          value="redirect"
          label={t("domainAccess.redirect")}
          description={t("domainAccess.redirectFor")}
        />
      </RadioGroup>
      {form.mode === "redirect" ? (
        <>
          <RedirectFields
            host={host}
            example={others[0] ?? "example.com"}
            target={target}
            onChange={(next) => setForm({ ...form, ...next })}
            errors={tried && problem ? [problem] : []}
          />
          <GatewayMoves route={route} others={others} />
        </>
      ) : null}
    </DomainDrawer>
  )
}

function GatewayMoves({ route, others }: { route: Schemas.Route; others: string[] }) {
  const t = useT()
  if (!isGateway(route) || others.length === 0) return null
  return (
    <p className="type-meta text-secondary">
      {t("domainAccess.gatewayMoves", t("common.list", others))}
    </p>
  )
}

function RedirectFields({
  host,
  example,
  target,
  onChange,
  errors,
}: {
  host: string
  example: string
  target: ReturnType<typeof resolved>
  onChange: (next: Partial<RedirectForm>) => void
  errors: string[]
}) {
  const t = useT()
  return (
    <>
      <FormField
        label={t("domainAccess.to")}
        hint={t("domainAccess.toHint", host, target.to || example)}
        errors={errors}
      >
        <Input
          size="sm"
          mono
          value={target.shown}
          placeholder={example}
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => onChange({ to: event.target.value })}
        />
      </FormField>
      <RadioGroup
        aria-label={t("domainAccess.kind")}
        value={target.permanent ? "permanent" : "temporary"}
        onValueChange={(value) => onChange({ permanent: value === "permanent" })}
      >
        <RadioOption
          value="temporary"
          label={t("domainAccess.temporary")}
          description={t("domainAccess.temporaryHint")}
        />
        <RadioOption
          value="permanent"
          label={t("domainAccess.permanent")}
          description={t("domainAccess.permanentHint")}
        />
      </RadioGroup>
    </>
  )
}
