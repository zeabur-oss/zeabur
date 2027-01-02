import { useState } from "react"

import type { Schemas } from "@/api/client"
import { FormField } from "@/components/form-field"
import { gateOf } from "@/components/gate"
import { useDeploy } from "@/components/plan/deploy"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import {
  buildLimitProblem,
  buildLimitsChange,
  buildMost,
  buildNumber,
  buildQuantity,
  type BuildLimit,
} from "@/model/project"
import { Input } from "@zeabur-oss/design-system/components/input"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

const kinds = ["buildMemory", "buildCpu"] as const
const labels = { buildMemory: "resources.memory", buildCpu: "resources.cpu" } as const
const units = { buildMemory: "projectSettings.gib", buildCpu: "projectSettings.cores" } as const

type Numbers = Record<BuildLimit, string>

const savedNumber = (kind: BuildLimit, saved: string | null | undefined) =>
  saved ? buildNumber(kind, saved) : ""

/** The most memory and CPU one build of the project may use. */
export function BuildDrawer({
  namespace,
  onClose,
}: {
  namespace: Schemas.ProjectNamespace
  onClose: () => void
}) {
  const t = useT()
  const gate = gateOf("changeBuildLimits", namespace.canAdopt, "project")
  const saved: Numbers = {
    buildMemory: savedNumber("buildMemory", namespace.buildMemory),
    buildCpu: savedNumber("buildCpu", namespace.buildCpu),
  }
  const [custom, setCustom] = useState(kinds.some((kind) => saved[kind] !== ""))
  const [numbers, setNumbers] = useState(saved)
  const { deploy, deploying, refusal, dialog } = useDeploy(namespace.name, onClose)
  const title = t("projectSettings.build")

  // What nobody edited keeps the words it was saved with, and is not checked again.
  const edited = (kind: BuildLimit) => numbers[kind] !== saved[kind]
  const valueOf = (kind: BuildLimit) => {
    if (!custom || numbers[kind] === "") return ""
    return edited(kind) ? buildQuantity(kind, numbers[kind]) : (namespace[kind] ?? "")
  }
  const problemOf = (kind: BuildLimit) =>
    numbers[kind] !== "" && edited(kind)
      ? buildLimitProblem(kind, numbers[kind], namespace)
      : undefined
  const ready =
    !deploying &&
    (!custom || (kinds.some((k) => numbers[k] !== "") && kinds.every((k) => !problemOf(k))))

  const save = (yaml?: boolean) => {
    if (!ready || !gate.open) return
    const values = { buildMemory: valueOf("buildMemory"), buildCpu: valueOf("buildCpu") }
    if (kinds.every((kind) => values[kind] === (namespace[kind] ?? ""))) return onClose()
    void deploy({
      title: t("title.buildLimits", namespace.name),
      changes: [buildLimitsChange(values)],
      yaml,
    })
  }
  return (
    <FormDrawer
      title={title}
      onClose={onClose}
      footer={
        <ReviewFooter
          note={t("projectSettings.buildWhen")}
          onCancel={onClose}
          onReview={save}
          yaml
          disabled={!ready}
          gate={gate}
          label={t("projectSettings.save")}
        />
      }
    >
      <ReviewForm onReview={save}>
        <RadioGroup
          aria-label={title}
          value={custom ? "custom" : "default"}
          onValueChange={(value) => setCustom(value === "custom")}
          disabled={!gate.open}
        >
          <RadioOption
            value="default"
            label={t("projectSettings.buildAuto")}
            description={t("projectSettings.buildAutoHint")}
          />
          <RadioOption
            value="custom"
            label={t("projectSettings.buildCustom")}
            description={t("projectSettings.buildCustomHint")}
          />
        </RadioGroup>
        {custom ? (
          <div className="grid grid-cols-2 gap-3">
            {kinds.map((kind) => (
              <LimitField
                key={kind}
                kind={kind}
                value={numbers[kind]}
                problem={problemOf(kind)}
                most={buildMost(kind, namespace)}
                disabled={!gate.open}
                onChange={(value) => setNumbers({ ...numbers, [kind]: value })}
              />
            ))}
          </div>
        ) : null}
        {refusal ? <Problem problem={refusal} /> : null}
      </ReviewForm>
      {dialog}
    </FormDrawer>
  )
}

function LimitField({
  kind,
  value,
  problem,
  most,
  disabled,
  onChange,
}: {
  kind: BuildLimit
  value: string
  problem: ReturnType<typeof buildLimitProblem>
  most: number | undefined
  disabled: boolean
  onChange: (value: string) => void
}) {
  const t = useT()
  // Rounded down, so the number shown is one the field takes.
  const max = most === undefined ? undefined : String(Math.floor(most * 10) / 10)
  const said = {
    invalid: t("projectSettings.buildInvalid"),
    tooLarge: t("projectSettings.buildTooLarge", max ?? ""),
  }
  return (
    <FormField
      label={t(labels[kind])}
      hint={max && !problem ? t("projectSettings.buildMost", max) : undefined}
      errors={problem ? [said[problem]] : []}
    >
      <span className="flex items-center gap-2">
        <Input
          inputMode="decimal"
          autoComplete="off"
          value={value}
          placeholder={t("projectSettings.buildEmpty")}
          disabled={disabled}
          onChange={(event) => onChange(event.target.value.trim())}
        />
        <span className="shrink-0 text-sm text-secondary">{t(units[kind])}</span>
      </span>
    </FormField>
  )
}
