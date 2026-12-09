import { useQuery } from "@tanstack/react-query"
import { useState, type ReactElement, type ReactNode } from "react"
import LockSimpleIcon from "~icons/ph/lock-simple"
import PlusIcon from "~icons/ph/plus"

import { projectQuery } from "@/api/queries"

import { FormField } from "@/components/form-field"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { usePlanStep } from "@/components/plan/planner"
import { useT, type Translate } from "@/i18n"
import { parseDotenv } from "@/model/env-edit"
import {
  ownSecret,
  secretVariableChanges,
  secretVariablesProblem,
  type SecretVariablesProblem,
} from "@/model/secret-variables"
import type { Service } from "@/model/service"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

/** "Add secret variable": a row action under the secret variables, or a button where the tab is
 * empty. `tip` wraps the button with why it is off, as the tab's other edits are. */
export function AddSecret({
  project,
  service,
  empty = false,
  hidden = false,
  disabled,
  tip,
}: {
  project: string
  service: Service
  empty?: boolean
  /** The tab is being edited, so the row action waits. */
  hidden?: boolean
  disabled: boolean
  tip: (button: ReactElement) => ReactNode
}) {
  const t = useT()
  const [adding, setAdding] = useState(false)
  const own = ownSecret(service.name)
  const exists = (useQuery(projectQuery(project)).data?.resources ?? []).some(
    (r) => r.kind === "Secret" && r.name === own,
  )
  const button = tip(
    <Button
      variant={empty ? "outline" : "ghost"}
      size={empty ? "sm" : "xs"}
      disabled={disabled}
      data-testid="add-secret"
      onClick={() => setAdding(true)}
    >
      {empty ? (
        <LockSimpleIcon aria-hidden="true" data-icon="inline-start" />
      ) : (
        <PlusIcon aria-hidden="true" data-icon="inline-start" />
      )}
      {t("vars.addSecret")}
    </Button>,
  )
  if (hidden) return null
  return (
    <>
      {empty ? (
        button
      ) : (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 py-2">
          {button}
          <span className="text-xs text-tertiary">{t("vars.secretGoesTo", own)}</span>
        </div>
      )}
      {adding ? (
        <AddSecretDrawer
          project={project}
          service={service}
          exists={exists}
          onClose={() => setAdding(false)}
        />
      ) : null}
    </>
  )
}

/** Adds variables whose values go in the service's own Secret. */
function AddSecretDrawer({
  project,
  service,
  exists,
  onClose,
}: {
  project: string
  service: Service
  /** The service's Secret is in the project. */
  exists: boolean
  onClose: () => void
}) {
  const own = ownSecret(service.name)
  const target = useTarget(service, own)
  const { containers, container } = target
  const t = useT()
  const step = usePlanStep(project, onClose)
  const [text, setText] = useState("")
  const [tried, setTried] = useState(false)
  const parsed = parseDotenv(text)
  const problem = problemText(
    t,
    { container, secret: own },
    secretVariablesProblem(parsed, target.taken, target.prefix),
  )
  const review = () => {
    setTried(true)
    if (problem) return
    step.plan({
      title: t("vars.addSecretPlan", service.name),
      changes: secretVariableChanges({
        workload: { kind: service.kind, name: service.name },
        container,
        exists,
        imported: target.imported,
        values: Object.fromEntries(parsed.entries.map((e) => [e.name, e.value])),
      }),
    })
  }
  return (
    <PlanDrawer
      step={step}
      onClose={onClose}
      title={t("vars.addSecret")}
      description={t(exists ? "vars.addSecretLead" : "vars.addSecretLeadNew", own)}
      footer={<ReviewFooter onCancel={onClose} onReview={review} />}
    >
      <ReviewForm onReview={review}>
        {containers.length > 1 ? (
          <FormField label={t("vars.container")}>
            <Select
              size="sm"
              translate="no"
              value={container}
              onValueChange={target.setContainer}
              items={containers.map((c) => ({ value: c.name, label: c.name }))}
            />
          </FormField>
        ) : null}
        <FormField
          label={t("shared.values")}
          hint={t("shared.valuesHint")}
          errors={tried && problem ? [problem] : []}
        >
          <Textarea
            mono
            rows={6}
            value={text}
            placeholder={"API_KEY=...\nDATABASE_PASSWORD=..."}
            spellCheck={false}
            autoComplete="off"
            onChange={(event) => setText(event.target.value)}
          />
        </FormField>
      </ReviewForm>
    </PlanDrawer>
  )
}

function problemText(
  t: Translate,
  where: { container: string; secret: string },
  problem: SecretVariablesProblem | undefined,
) {
  switch (problem?.kind) {
    case undefined:
      return undefined
    case "empty":
      return t("shared.needValues")
    case "unread":
      return t("shared.unread", problem.line)
    case "invalid":
      return `${problem.name}${t("common.colon")}${t("vars.problem.invalid")}`
    case "taken":
      return t("useShared.exists", problem.name)
    case "prefixed":
      return t("vars.secretPrefixed", where.container, where.secret, problem.prefix)
  }
}

/** The regular container the variables go to (the planner imports into those only), the names
 * it already sets in `env`, and how it reads the Secret `own`. */
function useTarget(service: Service, own: string) {
  const containers = service.containers.filter((c) => !c.init)
  const [container, setContainer] = useState(containers[0]?.name ?? "")
  const current = containers.find((c) => c.name === container)
  const reads = current?.importedEnv.find(
    (i) => i.source.kind === "Secret" && i.source.name === own,
  )
  return {
    containers,
    container,
    setContainer,
    taken: new Set(current?.env.map((e) => e.name)),
    imported: reads !== undefined,
    prefix: reads?.prefix ?? undefined,
  }
}
