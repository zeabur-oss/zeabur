// One setting for several services at once: a checkbox and the suggested value for each.
import { useId, useState } from "react"
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import type { Schemas } from "@/api/client"
import { useGate } from "@/components/gate"
import { projectPlanQuery } from "@/api/queries"
import { Citations } from "@/components/citations"
import { useDeploy } from "@/components/plan/deploy"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { WhatHappens } from "@/components/plan/what-happens"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
import { fixLink } from "@/model/fixes"
import { replaceEffects } from "@/model/replace-effects"
import {
  isMib,
  lacksMemoryLimit,
  setAsk,
  suggestedMib,
  type Setting,
  type Step,
} from "@/model/suggestions"
import { serviceTitle } from "@/model/service"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Input } from "@zeabur-oss/design-system/components/input"

interface Choice {
  on: boolean
  /** The memory limit in MiB, where it is asked for. */
  mib?: string
}

export function SetDrawer({
  step,
  requests,
  project,
  onClose,
}: {
  step: Extract<Step, { as: "set" }>
  /** Only what the containers reserve is missing: there is no limit to choose. */
  requests: boolean
  project: Schemas.Project
  onClose: () => void
}) {
  const t = useT()
  const gate = useGate(project.namespace, "changeServices")
  const { deploy, deploying, refusal, dialog } = useDeploy(project.namespace, onClose)
  const what = requests ? "requests" : step.type
  const [choices, setChoices] = useState<Record<string, Choice>>(() =>
    Object.fromEntries(
      step.settings.map(({ key, gap }) => [
        key,
        { on: true, mib: lacksMemoryLimit(gap) ? suggestedMib(gap) : undefined },
      ]),
    ),
  )
  const chosen = step.settings.flatMap((setting) => {
    const choice = choices[setting.key]
    return choice?.on ? [{ setting, mib: choice.mib }] : []
  })
  const services = new Set(chosen.map(({ setting }) => setting.gap.about)).size
  const effects = useEffects(
    step.settings,
    new Set(chosen.map(({ setting }) => setting.gap.about)),
    project,
  )
  const valid = chosen.every(({ mib }) => mib === undefined || isMib(mib))
  const apply = () => {
    if (chosen.length > 0 && valid && !deploying && gate.open)
      void deploy(setAsk(chosen, t(`gap.set.${what}`), project, t))
  }
  const [first] = step.settings
  return (
    <FormDrawer
      title={t(`gap.set.${what}`)}
      onClose={onClose}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={apply}
          disabled={chosen.length === 0 || !valid || deploying}
          gate={gate}
          label={t("gap.applyTo", services)}
        />
      }
    >
      <ReviewForm onReview={apply}>
        <div className="flex flex-col items-start gap-1.5">
          <p className="type-body text-pretty text-secondary">{t(`gap.setWhy.${what}`)}</p>
          {first ? <Citations gap={first.gap} /> : null}
        </div>
        <Card variant="list">
          {step.settings.map((setting) => (
            <SettingRow
              key={setting.key}
              setting={setting}
              name={nameOf(setting, project)}
              choice={choices[setting.key] ?? { on: false }}
              onChange={(choice) => setChoices({ ...choices, [setting.key]: choice })}
            />
          ))}
        </Card>
        <WhatHappens title={t("gap.happens")} lines={effects} />
        {step.rest.length > 0 ? <ByHand gaps={step.rest} project={project} /> : null}
        {refusal ? <Problem problem={refusal} /> : null}
      </ReviewForm>
      {dialog}
    </FormDrawer>
  )
}

const rolled: readonly string[] = ["Deployment", "StatefulSet", "DaemonSet"]

/** What setting it does to the services `chosen`, by the server's plan to restart all of them. */
function useEffects(settings: Setting[], chosen: Set<string>, project: Schemas.Project) {
  const t = useT()
  const workloads = project.services
    .map(({ kind, name }) => ({ kind, name }))
    .filter(({ kind, name }) => settings.some(({ gap }) => gap.about === `${kind}/${name}`))
  const restarted = workloads.filter(({ kind }) => rolled.includes(kind))
  const plan = useQuery({
    ...projectPlanQuery(project.namespace, {
      changes: restarted.map((workload) => ({ op: "restart" as const, workload })),
    }),
    enabled: restarted.length > 0,
  })
  const isChosen = ({ kind, name }: Schemas.WorkloadRef) => chosen.has(`${kind}/${name}`)
  const rollouts = plan.data?.preview.rollouts.filter((r) => isChosen(r.workload)) ?? []
  const scheduled = workloads.filter((w) => w.kind === "CronJob" && isChosen(w))
  return [
    ...(scheduled.length > 0
      ? [
          t(
            "gap.nextRun",
            t(
              "common.list",
              scheduled.map(({ name }) => name),
            ),
          ),
        ]
      : []),
    ...replaceEffects(t, rollouts),
  ]
}

function titleOf(gap: Schemas.ListedGap, project: Schemas.Project) {
  const service = project.services.find((s) => s.id === gap.service)
  return service ? serviceTitle(service) : gap.subject.name
}

const nameOf = ({ gap, container }: Setting, project: Schemas.Project) =>
  container ? `${titleOf(gap, project)} / ${container}` : titleOf(gap, project)

function SettingRow({
  setting,
  name,
  choice,
  onChange,
}: {
  setting: Setting
  name: string
  choice: Choice
  onChange: (choice: Choice) => void
}) {
  const t = useT()
  const id = useId()
  const detail = useDetail()(setting.gap, choice.mib !== undefined)
  const wrong = choice.on && choice.mib !== undefined && !isMib(choice.mib)
  return (
    <div className="flex items-center gap-3 px-4 py-3">
      <Checkbox id={id} checked={choice.on} onCheckedChange={(on) => onChange({ ...choice, on })} />
      <label htmlFor={id} className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="type-body font-medium wrap-anywhere text-main" translate="no">
          {name}
        </span>
        <span className="type-meta text-muted-foreground">
          {wrong ? (
            <span role="alert" className="text-fail-strong">
              {t("gap.limitInvalid")}
            </span>
          ) : (
            detail
          )}
        </span>
      </label>
      {choice.mib === undefined ? null : (
        <span className="flex shrink-0 items-center gap-2">
          <Input
            inputMode="numeric"
            autoComplete="off"
            className="w-20 text-right"
            aria-label={t("gap.limitOf", name)}
            aria-invalid={wrong}
            disabled={!choice.on}
            value={choice.mib}
            onChange={(event) => onChange({ ...choice, mib: event.target.value.trim() })}
          />
          <span className="type-body text-secondary">MiB</span>
        </span>
      )}
    </div>
  )
}

/** The line under a service: what the value rests on, or the value itself. */
function useDetail() {
  const t = useT()
  const { amount, memory } = useQuantityFormat()
  const resources = (
    { memoryUsedBytes, requests }: Schemas.ResourceValues,
    asksMemory: boolean,
  ) => {
    if (!asksMemory)
      return t("gap.reserves", [
        ...(requests.cpu ? [amount(requests.cpu, "cpu")] : []),
        ...(requests.memory ? [amount(requests.memory, "bytes")] : []),
      ])
    return memoryUsedBytes == null ? t("gap.notMeasured") : t("gap.uses", memory(memoryUsedBytes))
  }
  return ({ fix }: Schemas.Gap, asksMemory: boolean): string => {
    switch (fix.type) {
      case "setResources":
        return resources(fix.values, asksMemory)
      case "addReadinessCheck":
        return fix.values ? t("gap.port", fix.values.port) : ""
      default:
        return ""
    }
  }
}

/** Why a plan cannot make the change, and where it is made instead. */
export function OtherWay({ fix }: { fix: Schemas.Fix }) {
  const t = useT()
  if (fix.type !== "editInTool" && fix.type !== "recreateJob") return null
  return (
    <span className="type-meta text-muted-foreground">
      {fix.type === "editInTool" ? t("gap.editInTool", fix.tool) : t("gap.recreateJob")}
    </span>
  )
}

/** The services that are not set here, each with the page that asks for the value or the reason. */
function ByHand({ gaps, project }: { gaps: Schemas.ListedGap[]; project: Schemas.Project }) {
  const t = useT()
  return (
    <section className="flex flex-col gap-2">
      <h3 className="type-body font-medium text-main">{t("gap.byHand")}</h3>
      <Card variant="list">
        {gaps.map((gap) => {
          const form = fixLink(gap, project)
          return (
            <div
              key={`${gap.about}/${gap.message.params?.container}`}
              className="flex items-center gap-3 px-4 py-3"
            >
              <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                <span className="wrap-anywhere" translate="no">
                  {titleOf(gap, project)}
                </span>
                <OtherWay fix={gap.fix} />
              </span>
              {form ? (
                <Link {...form.link} className={buttonVariants({ variant: "outline", size: "sm" })}>
                  {t(form.label)}
                </Link>
              ) : null}
            </div>
          )
        })}
      </Card>
    </section>
  )
}
