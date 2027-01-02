import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import { unreadWhy, type Schemas } from "@/api/client"
import { configMapsQuery, secretKeysQuery } from "@/api/queries/objects"
import { projectQuery } from "@/api/queries/projects"
import { FormField } from "@/components/form-field"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { usePlanStep } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { useT, type Translate } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { readsKey } from "@/model/env-edit"
import { variableSourcesOf, type Service } from "@/model/service"
import { ContainerField } from "@/routes/service/container-field"
import { Input } from "@zeabur-oss/design-system/components/input"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"
import { Select } from "@zeabur-oss/design-system/components/select"

type Kind = "ConfigMap" | "Secret"
const VARIABLE = /^[A-Za-z_][A-Za-z0-9_]*$/

type Container = Schemas.Service["containers"][number]

/** The keys of a config file or secret, read only when one key is to be chosen. */
function useKeys(project: string, kind: Kind, name: string, wanted: boolean) {
  const configMaps = useQuery({
    ...configMapsQuery(project),
    enabled: wanted && kind === "ConfigMap",
  })
  const secrets = useQuery({
    ...secretKeysQuery(project),
    enabled: wanted && kind === "Secret",
  })
  if (kind === "Secret")
    return {
      keys: secrets.data?.items.find((s) => s.name === name)?.keys ?? [],
      unread: unreadWhy(secrets),
    }
  const found = configMaps.data?.items.find((c) => c.origin.name === name)
  return { keys: Object.keys(found?.data ?? {}), unread: unreadWhy(configMaps) }
}

function groupProblem(t: Translate, own: Container | undefined, kind: Kind, name: string) {
  return own?.importedEnv.some((i) => i.source.kind === kind && i.source.name === name)
    ? t("useShared.already", own.name)
    : undefined
}

function variableProblem(t: Translate, own: Container | undefined, variable: string) {
  if (!VARIABLE.test(variable)) return t("useShared.badVariable")
  return own?.env.some((e) => e.name === variable) ? t("useShared.exists", variable) : undefined
}

interface Asked {
  mode: "all" | "one"
  own: Container | undefined
  workload: Schemas.WorkloadRef
  container: string | undefined
  kind: Kind
  name: string
  variable: string
  key: string | undefined
}

/** The problems with what is asked, and the change once there are none. */
function planned(t: Translate, asked: Asked) {
  const { mode, own, workload, container, kind, name, variable, key } = asked
  if (mode === "all") {
    const problems = { group: groupProblem(t, own, kind, name), variable: undefined }
    const change: Schemas.Change = { op: "envImport", workload, container, kind, name }
    return { problems, change: name && !problems.group ? change : undefined }
  }
  const problems = { group: undefined, variable: variableProblem(t, own, variable) }
  if (!name || !key || problems.variable) return { problems, change: undefined }
  const valueFrom = readsKey({ kind, name, key })
  const change: Schemas.Change = {
    op: "env",
    workload,
    container,
    changes: [{ op: "set", name: variable, valueFrom }],
  }
  return { problems, change }
}

/** Read a config file or secret of the project in one container: every key (`envFrom`) or one key
 * (`env[].valueFrom`). */
export default function UseSharedDrawer({
  project,
  service,
  onClose,
}: {
  project: string
  service: Service
  onClose: () => void
}) {
  const t = useT()
  const step = usePlanStep(project, onClose)
  const workload = { kind: service.kind, name: service.name }
  const groups = variableSourcesOf(useQuery(projectQuery(project)).data?.resources ?? []).toSorted(
    (a, b) => Number(likely(b, workload)) - Number(likely(a, workload)),
  )
  const containers = service.containers.filter((c) => !c.init)
  const [container, setContainer] = useState(containers[0]?.name ?? "")
  const [chosen, setChosen] = useState(groupId(groups[0]))
  const [kind, name] = chosen.split("/") as [Kind, string]
  const [mode, setMode] = useState<"all" | "one">("all")
  const one = useOneKey(project, kind, name, mode === "one")
  const [tried, setTried] = useState(false)
  const { problems, change } = planned(t, {
    mode,
    own: containers.find((c) => c.name === container),
    workload,
    container: containers.length > 1 ? container : undefined,
    kind,
    name,
    variable: one.variable,
    key: one.key,
  })
  const disabled = !name || one.missing
  const review = (yaml?: boolean) => {
    setTried(true)
    if (disabled || !change) return
    step.plan({
      title: t("useShared.planTitle", name, service.name),
      service: workload,
      changes: [change],
      yaml,
    })
  }
  const shown = (message?: string) => (tried && message ? [message] : [])
  return (
    <PlanDrawer
      step={step}
      onClose={onClose}
      title={t("useShared.title", service.name)}
      description={t("useShared.lead")}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={review}
          yaml
          disabled={disabled}
          label={t("action.save")}
        />
      }
    >
      <ReviewForm onReview={review}>
        <GroupField
          groups={groups}
          service={workload}
          value={chosen}
          onChange={setChosen}
          errors={shown(problems.group)}
        />
        <ContainerField containers={containers} value={container} onChange={setContainer} />
        <fieldset className="flex flex-col gap-2">
          <legend className="mb-1.5 text-sm font-medium">{t("useShared.which")}</legend>
          <RadioGroup value={mode} onValueChange={(value) => setMode(value as typeof mode)}>
            <RadioOption
              value="all"
              label={t("vars.allKeys")}
              description={t("useShared.allHint")}
            />
            <RadioOption
              value="one"
              label={t("useShared.one")}
              description={t("useShared.oneHint")}
            />
          </RadioGroup>
        </fieldset>
        {mode === "one" ? <OneKeyFields one={one} errors={shown(problems.variable)} /> : null}
      </ReviewForm>
    </PlanDrawer>
  )
}

type Group = Schemas.Resource

/** The workloads other than `service` that read `group`. */
const readersBesides = (group: Group, service: Schemas.WorkloadRef) =>
  group.attribution.owners.filter((o) => o.kind !== service.kind || o.name !== service.name)

/** Other workloads read `group` and `service` does not yet: offered first. */
const likely = (group: Group, service: Schemas.WorkloadRef) =>
  readersBesides(group, service).length === group.attribution.owners.length &&
  group.attribution.owners.length > 0

const groupId = (group: Group | undefined) => (group ? `${group.kind}/${group.name}` : "")

function GroupField({
  groups,
  service,
  value,
  onChange,
  errors,
}: {
  groups: Group[]
  service: Schemas.WorkloadRef
  value: string
  onChange: (id: string) => void
  errors: string[]
}) {
  const t = useT()
  const chosen = groups.find((g) => groupId(g) === value)
  const others = chosen ? readersBesides(chosen, service) : []
  return (
    <FormField
      label={t("useShared.group")}
      hint={
        others.length > 0
          ? t(
              "useShared.usedBy",
              t(
                "common.list",
                others.map((o) => o.name),
              ),
            )
          : undefined
      }
      errors={errors}
    >
      <Select
        size="sm"
        translate="no"
        value={value}
        onValueChange={onChange}
        items={groups.map((g) => ({
          value: groupId(g),
          label: `${g.name} (${kindName(t, g.kind)})`,
        }))}
      />
    </FormField>
  )
}

/** One key of a group, and the variable it goes in: the key's name until another is typed. */
function useOneKey(project: string, kind: Kind, name: string, wanted: boolean) {
  const { keys, unread } = useKeys(project, kind, name, wanted)
  const [key, setKey] = useState<string>()
  const [variable, setVariable] = useState<string>()
  const picked = key && keys.includes(key) ? key : keys[0]
  return {
    keys,
    unread,
    /** It is wanted, and there is none to use. */
    missing: wanted && (!!unread || !picked),
    key: picked,
    setKey,
    variable: (variable ?? picked ?? "").trim(),
    setVariable,
  }
}

function OneKeyFields({ one, errors }: { one: ReturnType<typeof useOneKey>; errors: string[] }) {
  const t = useT()
  if (one.unread) return <Problem error={one.unread} />
  return (
    <div className="grid gap-4 sm:grid-cols-2">
      <FormField label={t("useShared.key")}>
        <Select
          size="sm"
          translate="no"
          value={one.key ?? ""}
          onValueChange={one.setKey}
          items={one.keys.map((k) => ({ value: k, label: k }))}
        />
      </FormField>
      <FormField label={t("useShared.variable")} errors={errors}>
        <Input
          size="sm"
          mono
          value={one.variable}
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => one.setVariable(event.target.value)}
        />
      </FormField>
    </div>
  )
}
