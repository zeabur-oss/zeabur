// The settings of the cluster's AI builder in a drawer: the form, then the review of its plan. Opened
// from Cluster → Settings and from a service whose project cannot use AI yet.
import { useMutation } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"

import { refreshAiBuilder, type AiPlan, type AiRequest } from "@/api/ai-builder"
import { isUnreachable } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { Outcome } from "@/components/ai-builder/outcome"
import { ProjectsField } from "@/components/ai-builder/projects-field"
import { PlanLines, planReady } from "@/components/ai-builder/review"
import { PlanDiffs } from "@/components/cluster-plan"
import { FoldedFields } from "@/components/folded-fields"
import { FormField } from "@/components/form-field"
import { useProjectTitle } from "@/components/members/access"
import { StepDrawer, type Step } from "@/components/members/frame"
import { ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"
import { useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import {
  addressProblem,
  aiForm,
  aiOutcome,
  aiRequest,
  keyNeed,
  ownSignIn,
  projectsAdded,
  providerChoices,
  providerName,
  providerOf,
  refusedKeys,
  withProvider,
  type AiForm,
  type AiSettings,
  type Outcome as Done,
} from "@/model/ai-builder"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card, CardRow } from "@zeabur-oss/design-system/components/card"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Select } from "@zeabur-oss/design-system/components/select"

interface Reviewed {
  request: AiRequest
  plan: AiPlan
}

interface FieldsProps {
  settings: AiSettings
  form: AiForm
  set: (patch: Partial<AiForm>) => void
}

/** Plans what the form asks for, and applies the plan once it was reviewed. */
function useAiChange(onSaved: () => void, onClose: () => void) {
  const [review, setReview] = useState<Reviewed>()
  const [done, setDone] = useState<Done>()
  // The request holds the key, so nothing keeps it once the drawer is gone.
  const plan = useMutation({
    mutationFn: async (request: AiRequest) => await zeabur.planAiBuilder(request),
    onSuccess: (planned, request) => setReview({ plan: planned, request }),
    gcTime: 0,
  })
  const apply = useMutation({
    mutationFn: async ({ plan: { id }, request }: Reviewed) =>
      await zeabur.applyAiBuilder({ planId: id, request }),
    onSuccess: async (applied, { request }) => {
      await refreshAiBuilder()
      const outcome = aiOutcome(request, applied)
      if (outcome.kind === "done") return onClose()
      if (outcome.kind === "unconfirmed") onSaved()
      setDone(outcome)
      setReview(undefined)
    },
    onError: (error) => {
      if (isUnreachable(error)) setDone({ kind: "unknown", issue: "unknown", undone: [] })
      setReview(undefined)
    },
    gcTime: 0,
  })
  return {
    review,
    done,
    error: plan.error ?? (done ? null : apply.error),
    planning: plan.isPending,
    saving: apply.isPending,
    back: () => setReview(undefined),
    save: apply.mutate,
    plan: (request: AiRequest) => {
      setDone(undefined)
      apply.reset()
      plan.mutate(request)
    },
  }
}

const formTitle = (settings: AiSettings) =>
  refusedKeys(settings)
    ? "aiBuilder.replaceKey"
    : settings.agent
      ? "aiBuilder.edit"
      : "aiBuilder.setUp"

export function AiBuilderForm({
  settings,
  project,
  onClose,
}: {
  settings: AiSettings
  /** Checked from the start: the project the person came from. */
  project?: string
  onClose: () => void
}) {
  const t = useT()
  const [form, setForm] = useState(() => aiForm(settings, project))
  const set = (patch: Partial<AiForm>) => setForm((f) => ({ ...f, ...patch }))
  // The key is saved then; what is left needs it only for a project that still has none.
  const change = useAiChange(() => set({ key: "", useKey: false }), onClose)
  const { review, done, error, saving } = change
  const request = aiRequest(settings, form)
  const send = () => {
    if (request && !change.planning) change.plan(request)
  }
  const again =
    done?.kind === "unknown"
      ? { label: t("aiBuilder.checkAgain"), run: () => void refreshAiBuilder().then(onClose) }
      : undefined
  const title = t(formTitle(settings))

  return (
    <StepDrawer
      title={title}
      onClose={onClose}
      step={
        review
          ? reviewStep({ review, saving, onBack: change.back, onSave: change.save, t })
          : undefined
      }
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={again?.run ?? send}
          disabled={!again && (!request || change.planning)}
          label={again?.label ?? (done ? t("common.retry") : undefined)}
        />
      }
    >
      <ReviewForm onReview={again?.run ?? send}>
        {done ? <Outcome done={done} before={!!settings.agent} /> : null}
        {error ? <Problem error={error} what={title} /> : null}
        <Fields settings={settings} form={form} set={set} />
        {/* The footer's button is outside the form, so Enter needs one in it. */}
        <button type="submit" hidden />
      </ReviewForm>
    </StepDrawer>
  )
}

function reviewStep({
  review,
  saving,
  onBack,
  onSave,
  t,
}: {
  review: Reviewed
  saving: boolean
  onBack: () => void
  onSave: (review: Reviewed) => void
  t: ReturnType<typeof useT>
}): Step {
  const { plan, request } = review
  return {
    body: <PlanDiffs writes={plan.writes} describe={<PlanLines plan={plan} request={request} />} />,
    footer: (
      <div className="flex items-center justify-end gap-2">
        <Button variant="ghost" size="sm" disabled={saving} onClick={onBack}>
          {t("plan.back")}
        </Button>
        <Button
          size="sm"
          loading={saving}
          disabled={!planReady(plan)}
          onClick={() => onSave(review)}
        >
          {t("projectSettings.save")}
        </Button>
      </div>
    ),
  }
}

function Fields({ settings, form, set }: FieldsProps) {
  const t = useT()
  const own = form.useKey ? undefined : ownSignIn(settings)
  if (own)
    return (
      <>
        <ProviderField settings={settings} form={form} set={set} fixed />
        <SignIn
          name={
            own.type === "secret" ? t("aiBuilder.secretKey", own.name) : t("aiBuilder.identity")
          }
          onUseKey={() => set({ useKey: true })}
        />
        <ModelField settings={settings} form={form} set={set} />
        <Sends form={form} />
      </>
    )
  return (
    <>
      <ProviderField settings={settings} form={form} set={set} />
      <KeyField settings={settings} form={form} set={set} />
      <ModelField settings={settings} form={form} set={set} />
      <ProjectsField
        settings={settings}
        chosen={form.projects}
        onChosen={(projects) => set({ projects })}
      />
      <Sends form={form} />
      <Address form={form} set={set} />
    </>
  )
}

function Sends({ form }: { form: AiForm }) {
  const t = useT()
  return (
    <p className="type-body text-secondary">{t("aiBuilder.sends", providerName(form.provider))}</p>
  )
}

function ProviderField({ settings, form, set, fixed = false }: FieldsProps & { fixed?: boolean }) {
  const t = useT()
  return (
    <FormField
      label={t("aiBuilder.provider")}
      hint={fixed ? t("aiBuilder.providerFixed") : undefined}
    >
      <Select
        className="w-full"
        disabled={fixed}
        value={form.provider}
        onValueChange={(next) => set(withProvider(settings, form, next as string))}
        items={providerChoices(settings.agent?.provider ?? form.provider).map((id) => ({
          value: id,
          label: providerName(id),
        }))}
      />
    </FormField>
  )
}

function ModelField({ settings, form, set }: FieldsProps) {
  const t = useT()
  const provider = providerOf(form.provider)
  const { agent, modelUnknownAt } = settings
  const unknown =
    !!modelUnknownAt && form.model === agent?.model && form.provider === agent.provider
  return (
    <FormField
      label={t("aiBuilder.model")}
      errors={unknown ? [t("aiBuilder.modelUnknown", providerName(form.provider), form.model)] : []}
      aside={
        provider ? (
          <External href={provider.models}>{t("aiBuilder.modelNames", provider.name)}</External>
        ) : undefined
      }
    >
      <Input
        mono
        value={form.model}
        maxLength={256}
        autoComplete="off"
        onChange={(event) => set({ model: event.target.value })}
      />
    </FormField>
  )
}

/** The sign-in set in YAML, which saving here keeps. */
function SignIn({ name, onUseKey }: { name: string; onUseKey: () => void }) {
  const t = useT()
  return (
    <div role="group" aria-label={t("aiBuilder.signIn")} className="flex flex-col gap-1.5">
      <span className="type-body font-medium text-main">{t("aiBuilder.signIn")}</span>
      <Card variant="list">
        <CardRow label={name} description={t("aiBuilder.identityHint")}>
          <Button type="button" variant="outline" size="sm" onClick={onUseKey}>
            {t("aiBuilder.useKey")}
          </Button>
        </CardRow>
      </Card>
    </div>
  )
}

/** Under the key: whether it is needed and what it does, and in red that the last one was refused. */
function useKeyWords(settings: AiSettings, form: AiForm) {
  const t = useT()
  const { locale } = useI18n()
  const title = useProjectTitle()
  const names = (projects: string[]) => t("common.list", projects.map(title))
  const refused = form.key ? undefined : refusedKeys(settings)
  const need = keyNeed(settings, form)
  const hints = {
    first: () => t("aiBuilder.keyLater"),
    other: () => t("aiBuilder.keyForOther"),
    added: () => t("aiBuilder.keyForNew", names(projectsAdded(settings, form))),
  }
  return {
    hint: refused ? undefined : hints[need ?? "first"](),
    placeholder: t(refused || need ? "aiBuilder.pasteKey" : "aiBuilder.keepKey"),
    errors: refused
      ? [
          t(
            "aiBuilder.keyRefused",
            providerName(settings.agent?.provider ?? form.provider),
            names(refused.projects),
            formatAgo(refused.at, locale),
          ),
        ]
      : [],
  }
}

function KeyField({ settings, form, set }: FieldsProps) {
  const t = useT()
  const { hint, placeholder, errors } = useKeyWords(settings, form)
  const provider = providerOf(form.provider)
  return (
    <FormField
      label={t("aiBuilder.key")}
      hint={hint}
      errors={errors}
      aside={
        provider ? (
          <External href={provider.keys}>{t("aiBuilder.createKey", provider.name)}</External>
        ) : undefined
      }
    >
      <Input
        mono
        type="password"
        value={form.key}
        placeholder={settings.agent ? placeholder : provider?.keyExample}
        autoComplete="new-password"
        onChange={(event) => set({ key: event.target.value })}
      />
    </FormField>
  )
}

function Address({ form, set }: Omit<FieldsProps, "settings">) {
  const t = useT()
  return (
    <FoldedFields label={t("projectSettings.advanced")} refused={form.address !== ""}>
      <FormField
        label={t("aiBuilder.address")}
        hint={t("aiBuilder.addressHint")}
        errors={addressProblem(form.address) ? [t("aiBuilder.addressBad")] : []}
      >
        <Input
          mono
          inputMode="url"
          value={form.address}
          placeholder={providerOf(form.provider)?.address}
          autoComplete="off"
          onChange={(event) => set({ address: event.target.value })}
        />
      </FormField>
    </FoldedFields>
  )
}

function External({ href, children }: { href: string; children: ReactNode }) {
  return (
    <a
      href={href}
      target="_blank"
      rel="noreferrer"
      className={buttonVariants({ variant: "link", size: "xs" })}
    >
      {children}
      <ArrowSquareOutIcon aria-hidden="true" data-icon="inline-end" />
    </a>
  )
}
