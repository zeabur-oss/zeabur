import { useState } from "react"

import type { Schemas } from "@/api/client"
import { FormField } from "@/components/form-field"
import { useT, type Translate } from "@/i18n"
import {
  AlsoFor,
  DomainDrawer,
  otherHosts,
  routeRef,
  useReview,
  type DomainDrawerProps,
} from "@/routes/service/domain-drawer"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

interface PasswordForm {
  on: boolean
  /** A password already set stays until Change is chosen. */
  changing: boolean
  username: string
  password: string
}

/** Traefik reads `user:hash` lines; bcrypt reads at most 72 bytes. */
function problemsOf(t: Translate, { username, password }: PasswordForm) {
  const long = new TextEncoder().encode(password).length > 72
  return {
    username: /^[^\s:]+$/.test(username) ? undefined : t("domainAccess.badUser"),
    password: password.length < 8 || long ? t("domainAccess.badPassword") : undefined,
  }
}

function changesOf(
  route: Schemas.RouteRef,
  { on, changing, username, password }: PasswordForm,
  protectedNow: boolean,
): Schemas.Change[] {
  if (on && changing) return [{ op: "basicAuth", route, user: { username, password } }]
  return !on && protectedNow ? [{ op: "basicAuth", route }] : []
}

/** 144 random bits, in letters and digits that need no escaping. */
const randomPassword = () =>
  btoa(String.fromCharCode(...crypto.getRandomValues(new Uint8Array(18))))
    .replaceAll("+", "-")
    .replaceAll("/", "_")

/** Ask for a password on every domain of an Ingress that Traefik serves. */
export default function DomainPasswordDrawer(props: DomainDrawerProps) {
  const { route } = props
  const t = useT()
  const protectedNow = route.basicAuth != null
  const [form, setForm] = useState<PasswordForm>({
    on: protectedNow,
    changing: !protectedNow,
    username: "",
    password: "",
  })
  const problems = form.on && form.changing ? problemsOf(t, form) : {}
  const { tried, drawer } = useReview(props, {
    title: t("domainAccess.passwordPlan", route.name),
    changes: changesOf(routeRef(route), form, protectedNow),
    wrong: Object.values(problems).some(Boolean),
  })
  return (
    <DomainDrawer title={t("domainPage.password")} {...drawer}>
      <RadioGroup
        aria-label={t("domainPage.password")}
        value={form.on ? "ask" : "open"}
        onValueChange={(value) => setForm({ ...form, on: value === "ask" })}
      >
        <RadioOption value="open" label={t("domainPage.noPassword")} />
        <RadioOption
          value="ask"
          label={t("domainAccess.password")}
          description={t("domainAccess.passwordFor")}
        />
      </RadioGroup>
      {form.on ? (
        <>
          <NameAndPassword form={form} onChange={setForm} errors={tried ? problems : {}} />
          <p className="type-meta text-secondary">{t("domainAccess.passwordStopsCheck")}</p>
        </>
      ) : null}
      <AlsoFor hosts={otherHosts(props)} />
    </DomainDrawer>
  )
}

function NameAndPassword({
  form,
  onChange,
  errors,
}: {
  form: PasswordForm
  onChange: (form: PasswordForm) => void
  errors: { username?: string; password?: string }
}) {
  const t = useT()
  if (!form.changing)
    return (
      <div className="flex flex-wrap items-center gap-2">
        <span className="type-body text-secondary">{t("domainAccess.passwordSet")}</span>
        <Button variant="outline" size="xs" onClick={() => onChange({ ...form, changing: true })}>
          {t("domainAccess.change")}
        </Button>
      </div>
    )
  return (
    <>
      <FormField label={t("domainAccess.username")} errors={[errors.username]}>
        <Input
          size="sm"
          mono
          value={form.username}
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => onChange({ ...form, username: event.target.value })}
        />
      </FormField>
      <FormField
        label={t("domainAccess.newPassword")}
        hint={t("domainAccess.passwordHint")}
        errors={[errors.password]}
      >
        <div className="flex items-center gap-2">
          <Input
            size="sm"
            mono
            className="min-w-0 flex-1"
            value={form.password}
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => onChange({ ...form, password: event.target.value })}
          />
          <Button
            variant="secondary"
            size="sm"
            onClick={() => onChange({ ...form, password: randomPassword() })}
          >
            {t("domainAccess.random")}
          </Button>
        </div>
      </FormField>
    </>
  )
}
