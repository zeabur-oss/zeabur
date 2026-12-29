// The drawers of connected apps: a new one, and one that is connected, with its values, its edit,
// a new secret and the end of the connection.
import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"
import { toast } from "sonner"

import { toProblem } from "@/api/client"
import { memberPlanQuery, type MemberChange } from "@/api/members"
import {
  AddressList,
  AppFields,
  NewAppValues,
  useEditLines,
  Value,
  type FieldRefusal,
} from "@/components/members/app-form"
import { Connection, useAppShown, type ShownApp } from "@/components/members/app-shown"
import { StepDrawer, type Step } from "@/components/members/frame"
import { MemberPlan, useMemberPlan, type PlanWords } from "@/components/members/member-plan"
import { ReviewFooter } from "@/components/plan/plan-drawer"
import { useI18n, useT } from "@/i18n"
import {
  appChange,
  formOf,
  validAppName,
  type AppForm,
  type ConnectedApp,
} from "@/model/connected-apps"
import { problemText, refusedField } from "@/model/problem"
import { Button } from "@zeabur-oss/design-system/components/button"

/** Why the server refused a value of `change`; the review then stays closed. */
function useFieldRefusal(change: MemberChange | undefined): FieldRefusal | undefined {
  const { t, locale } = useI18n()
  const { error } = useQuery(memberPlanQuery(change))
  if (!change || !error) return undefined
  const problem = toProblem(error)
  const { fields } = problem
  if (!fields?.length) return undefined
  return {
    at: (field) => refusedField(fields, field) !== undefined,
    message: problemText(t, locale, problem).headline,
  }
}

/** The form of an app and its review, for a new app or for `app`. */
function useAppForm(
  app: ConnectedApp | undefined,
  wordsOf: (form: AppForm) => Omit<PlanWords, "onBack">,
  onClose: () => void,
): { fields: ReactNode; footer: ReactNode; step: Step | undefined } {
  const [form, setForm] = useState(() => formOf(app))
  const [tried, setTried] = useState(false)
  const [reviewing, setReviewing] = useState(false)
  const change = reviewing ? appChange(form, app) : undefined
  const refusal = useFieldRefusal(change)
  const plan = useMemberPlan(
    change,
    { ...wordsOf(form), onBack: () => setReviewing(false) },
    onClose,
  )
  const onForm = (next: AppForm) => {
    setReviewing(false)
    setForm(next)
  }
  const review = () => {
    setTried(true)
    // Without empty lines, and with each address once.
    const addresses = form.addresses.filter(
      ({ value }, index, all) => value && all.findIndex((row) => row.value === value) === index,
    )
    if (!validAppName(form.name) || (addresses.length === 0 && form.addresses.length > 0)) return
    setForm({ ...form, addresses })
    setReviewing(true)
  }
  return {
    fields: <AppFields app={app} form={form} onForm={onForm} tried={tried} refusal={refusal} />,
    footer: <ReviewFooter onCancel={onClose} onReview={review} />,
    step: refusal ? undefined : plan,
  }
}

export function ConnectAppDrawer({
  issuer,
  onClose,
}: {
  issuer: string | undefined
  onClose: () => void
}) {
  const t = useT()
  const [connected, setConnected] = useState<ShownApp>()
  const { fields, footer, step } = useAppForm(
    undefined,
    (form) => ({
      consequence: form.clusterAccess ? t("apps.plan.clusterAccess", form.name) : undefined,
      lines: [],
      values: <NewAppValues form={form} />,
      action: t("apps.connect"),
      onApplied: ({ app }) =>
        app
          ? setConnected({
              title: t("apps.shown.connected", form.name),
              name: form.name,
              credentials: app,
            })
          : onClose(),
    }),
    onClose,
  )
  const shown = useAppShown(connected, issuer, onClose)
  return (
    <StepDrawer
      title={t("apps.connectTitle")}
      description={t("apps.everyone")}
      step={shown ?? step}
      onClose={onClose}
      footer={footer}
    >
      {fields}
    </StepDrawer>
  )
}

export function AppDrawer({
  app,
  issuer,
  onClose,
}: {
  app: ConnectedApp
  issuer: string | undefined
  onClose: () => void
}) {
  const [editing, setEditing] = useState(false)
  return editing ? (
    <EditAppDrawer app={app} onClose={() => setEditing(false)} />
  ) : (
    <AppValuesDrawer app={app} issuer={issuer} onEdit={() => setEditing(true)} onClose={onClose} />
  )
}

function EditAppDrawer({ app, onClose }: { app: ConnectedApp; onClose: () => void }) {
  const t = useT()
  const editLines = useEditLines()
  const { fields, footer, step } = useAppForm(
    app,
    (form) => ({
      consequence:
        form.clusterAccess && !app.clusterAccess
          ? t("apps.plan.clusterAccess", form.name)
          : undefined,
      lines: editLines(app, form),
      action: t("projectSettings.save"),
      onApplied: () => {
        toast.success(t("apps.saved", form.name))
        onClose()
      },
    }),
    onClose,
  )
  return (
    <StepDrawer
      title={t("apps.editTitle", app.name)}
      description={t("apps.everyone")}
      step={step}
      onClose={onClose}
      footer={footer}
    >
      {fields}
    </StepDrawer>
  )
}

function AppValuesDrawer({
  app,
  issuer,
  onEdit,
  onClose,
}: {
  app: ConnectedApp
  issuer: string | undefined
  onEdit: () => void
  onClose: () => void
}) {
  const t = useT()
  const [replaced, setReplaced] = useState<ShownApp>()
  const shown = useAppShown(replaced, issuer, () => setReplaced(undefined))
  return (
    <StepDrawer
      title={app.name}
      description={t("apps.everyone")}
      step={shown}
      onClose={onClose}
      footer={
        <Button size="sm" variant="outline" onClick={onEdit}>
          {t("apps.edit")}
        </Button>
      }
    >
      <div className="flex flex-col gap-6 text-sm">
        <AppValues app={app} issuer={issuer} />
        {app.kind === "server" ? <Secret app={app} onReplaced={setReplaced} /> : null}
        <Disconnect app={app} onDisconnected={onClose} />
      </div>
    </StepDrawer>
  )
}

function AppValues({ app, issuer }: { app: ConnectedApp; issuer: string | undefined }) {
  const t = useT()
  return (
    <dl className="flex flex-col gap-5">
      <Value label={t("apps.where")}>{t(`apps.kind.${app.kind}`)}</Value>
      <Value label={t("apps.addresses")}>
        {app.addresses.length > 0 ? <AddressList addresses={app.addresses} /> : t("apps.noAddress")}
      </Value>
      {app.homeUrl ? (
        <Value label={t("apps.homeUrl")}>
          <AddressList addresses={[app.homeUrl]} />
        </Value>
      ) : null}
      {app.clusterAccess ? (
        <Value label={t("apps.clusterAccess")}>{t("apps.clusterAccessHint")}</Value>
      ) : null}
      {app.otherAudiences.length > 0 ? (
        <Value label={t("apps.otherAudiences")}>
          <AddressList addresses={app.otherAudiences} />
        </Value>
      ) : null}
      <Connection issuer={issuer} clientId={app.clientId} />
    </dl>
  )
}

/** Something to do with the app, in a dialog of its own that says what it does first. */
function Action({
  hint,
  label,
  destructive,
  children,
}: {
  hint: string
  label: string
  destructive?: boolean
  children: (close: () => void) => ReactNode
}) {
  const [asking, setAsking] = useState(false)
  return (
    <div className="flex items-center justify-between gap-3 border-t border-v2-border pt-4">
      <p className="text-pretty text-secondary">{hint}</p>
      <Button
        size="sm"
        variant={destructive ? "secondary-destructive" : "outline"}
        onClick={() => setAsking(true)}
      >
        {label}
      </Button>
      {asking ? children(() => setAsking(false)) : null}
    </div>
  )
}

function Secret({
  app: { clientId, name },
  onReplaced,
}: {
  app: ConnectedApp
  onReplaced: (shown: ShownApp) => void
}) {
  const t = useT()
  return (
    <Action hint={t("apps.secretHint")} label={t("apps.replace")}>
      {(close) => (
        <MemberPlan
          title={t("apps.replaceTitle", name)}
          change={{ op: "replaceAppSecret", clientId }}
          consequence={t("apps.replaceConsequence", name)}
          lines={[]}
          action={t("apps.replace")}
          destructive
          onClose={close}
          onApplied={({ app }) => {
            close()
            if (app) onReplaced({ title: t("apps.shown.replaced", name), name, credentials: app })
          }}
        />
      )}
    </Action>
  )
}

function Disconnect({
  app: { clientId, name },
  onDisconnected,
}: {
  app: ConnectedApp
  onDisconnected: () => void
}) {
  const t = useT()
  return (
    <Action hint={t("apps.disconnectHint")} label={t("apps.disconnect")} destructive>
      {(close) => (
        <MemberPlan
          title={t("apps.disconnectTitle", name)}
          change={{ op: "disconnectApp", clientId }}
          consequence={t("apps.disconnectConsequence", name)}
          lines={[t("apps.disconnectStays", name)]}
          action={t("apps.disconnect")}
          destructive
          onClose={close}
          onApplied={() => {
            toast.success(t("apps.disconnected", name))
            onDisconnected()
          }}
        />
      )}
    </Action>
  )
}
