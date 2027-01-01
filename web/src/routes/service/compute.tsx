import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { nodesQuery } from "@/api/queries/nodes"
import { recommendationsQuery, usageQuery } from "@/api/queries/usage"
import { AmountInput } from "@/components/amount-input"
import { FormField } from "@/components/form-field"
import { GateTip, useGate } from "@/components/gate"
import { saidEdit, useHold, type SaidEdit } from "@/components/plan/draft"
import { useEdit } from "@/components/plan/use-edit"
import { usePlanner } from "@/components/plan/planner"
import { NameRow } from "@/components/rename"
import { useI18n, useT, type Translate } from "@/i18n"
import { exactBytes, memoryOf, millicoresOf, type Dimension } from "@/lib/amount"
import { formatAgo } from "@/lib/format"
import { useQuantityFormat } from "@/lib/quantity"
import {
  amountKeys,
  amountProblem,
  computeChanges,
  computeOf,
  computeValid,
  dimensionOf,
  exceededMemoryMax,
  replicasProblem,
  type AmountKey,
  type Compute as ComputeValues,
  type ComputeProblem,
} from "@/model/compute-edit"
import { lowest, scalingOf } from "@/model/scaling"
import { suggestionFor } from "@/model/recommendation"
import { outOfMemory, type Service } from "@/model/service"
import { ScalingRow, useScaling } from "@/routes/service/event-scaling"
import { ServiceServersRow } from "@/routes/service/servers"
import { busiest, rowWarnings, type TypedAmounts } from "@/model/usage-warning"
import { SettingButton, SettingDrawer, SettingRow, useReadOnly } from "@/components/setting-rows"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"

type Container = ComputeValues["containers"][number]

const problemWord = {
  replicas: "form.badReplicas",
  quantity: "form.badQuantity",
  aboveLimit: "form.requestAboveLimit",
} as const

function useProblemWord() {
  const t = useT()
  return (problem: ComputeProblem | undefined) => problem && t(problemWord[problem])
}

/** Replicas, and each container's maximums and reserved amounts. */
export function ComputeRows({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const readOnly = useReadOnly()
  const workload = { kind: service.kind, name: service.name }
  const { amount } = useQuantityFormat()
  const { rule, horizontal, loading, unread, manual } = useScaling(project, service)
  const maximum = useQuery(usageQuery(project)).data?.maxMemoryLimitBytes ?? undefined
  const now = computeOf(service)
  // Two edits, so that a change of an amount does not hold the number of replicas.
  const replicas = useEdit(rule ? String(lowest(rule)) : now.replicas)
  const containers = useEdit(now.containers)
  const before = { replicas: replicas.before, containers: containers.before }
  const values = { replicas: replicas.value, containers: containers.value }
  const fixed = (compute: ComputeValues) => (manual ? compute : { ...compute, replicas: undefined })
  const changes = readOnly ? [] : computeChanges(workload, fixed(before), fixed(values))
  const blocked = computeValid(fixed(values), maximum, before)
    ? undefined
    : t("form.computeBlocked")
  useHold(
    "compute",
    changes.length > 0
      ? {
          changes,
          said: computeSaid(t, amount, fixed(before), fixed(values)),
          blocked,
          scope: { ops: ["scale", "resources"], workload },
          applied: () => {
            if (manual) replicas.applied()
            containers.applied()
          },
        }
      : undefined,
  )
  if (service.kind === "Job") return <SettingRow label={t("form.compute")} hint={t("form.jobs")} />
  const several = values.containers.length > 1
  return (
    <>
      {values.replicas === undefined ? null : (
        <>
          <ReplicasRow
            rule={rule}
            horizontal={horizontal}
            loading={loading}
            unread={unread}
            replicas={values.replicas}
            onChange={replicas.set}
          />
          <ScalingRow
            project={project}
            service={service}
            replicas={values.replicas}
            onApplied={replicas.applied}
          />
        </>
      )}
      {values.containers.map((container, index) => (
        <ContainerRows
          key={container.name}
          project={project}
          service={service}
          container={container}
          exceeded={exceededMemoryMax(
            container.memoryLimit,
            before.containers[index]?.memoryLimit,
            maximum,
          )}
          name={several ? container.name : undefined}
          onChange={(patch) =>
            containers.set(values.containers.map((c, i) => (i === index ? { ...c, ...patch } : c)))
          }
        />
      ))}
      <ServiceServersRow project={project} service={service} />
    </>
  )
}

function ReplicasRow({
  horizontal,
  rule,
  loading,
  unread,
  replicas,
  onChange,
}: {
  horizontal: boolean
  rule?: Schemas.ScalingRule
  /** Whether a rule sets the replicas is not known yet, so neither is what an edit changes. */
  loading: boolean
  /** The rules could not be read. */
  unread: boolean
  replicas: string
  onChange: (replicas: string) => void
}) {
  const t = useT()
  const automatic = horizontal && !rule
  const disabled = loading || unread || automatic
  const problem = disabled ? undefined : replicasProblem(replicas)
  return (
    <SettingRow
      label={t("form.replicas")}
      hint={
        unread ? (
          t("scaling.unread")
        ) : automatic ? (
          t("scaling.automatic")
        ) : rule ? (
          <OtherwiseHint rule={rule} replicas={replicas} />
        ) : undefined
      }
      error={useProblemWord()(problem)}
      value={replicas}
    >
      <Input
        size="sm"
        mono
        inputMode="numeric"
        aria-label={t("form.replicas")}
        disabled={disabled}
        aria-invalid={problem !== undefined}
        className="w-full sm:w-28"
        value={replicas}
        onChange={(event) => onChange(event.target.value)}
      />
    </SettingRow>
  )
}

/** When a service has the number in the field, where hours or other work change it. */
function OtherwiseHint({ rule, replicas }: { rule: Schemas.ScalingRule; replicas: string }) {
  const t = useT()
  const hours = scalingOf(rule, 0).hours.length > 0
  if (replicas.trim() === "0") return t(hours ? "scaling.zeroOutside" : "scaling.zeroIdle")
  return t(hours ? "scaling.outside" : "scaling.fewest")
}

/** Each changed amount as `Maximum memory 256 MiB → 512 MiB`. */
function computeSaid(
  t: Translate,
  amount: (raw: string, dimension: Dimension) => string,
  before: ComputeValues,
  after: ComputeValues,
): SaidEdit[] {
  const several = after.containers.length > 1
  const amounts = after.containers.flatMap((c, i) =>
    amountKeys.flatMap((key) => {
      const was = before.containers[i]?.[key] ?? ""
      const now = c[key].trim()
      if (was === now) return []
      const none = t(key.endsWith("Limit") ? "form.unlimited" : "form.notSet")
      const word = (value: string) => (value ? amount(value, dimensionOf(key)) : none)
      const label = t(`form.${key}`)
      return [saidEdit(several ? `${c.name} ${label}` : label, word(was), word(now))]
    }),
  )
  return after.replicas === undefined || after.replicas === before.replicas
    ? amounts
    : [saidEdit(t("form.replicas"), before.replicas ?? "", after.replicas), ...amounts]
}

function ContainerRows({
  project,
  service,
  container,
  name,
  exceeded,
  onChange,
}: {
  project: string
  service: Service
  container: Container
  name?: string
  exceeded?: number
  onChange: (patch: Partial<TypedAmounts>) => void
}) {
  const t = useT()
  const { locale } = useI18n()
  const task = service.kind === "CronJob"
  const stopped = outOfMemory(
    service.pods.flatMap((p) => p.containerStatuses ?? []).filter((c) => c.name === container.name),
  )
  return (
    <>
      <LimitRow
        amounts={container}
        limit="memoryLimit"
        exceeded={exceeded}
        name={name}
        hint={
          stopped ? (
            <span className="text-warn-strong">
              {stopped.at
                ? t("form.outOfMemoryAt", formatAgo(stopped.at, locale))
                : t("form.outOfMemory")}
            </span>
          ) : (
            t(task ? "form.memoryLimitTask" : "form.memoryLimitHint")
          )
        }
        onChange={onChange}
      />
      <LimitRow
        amounts={container}
        limit="cpuLimit"
        name={name}
        hint={t("form.cpuLimitHint")}
        onChange={onChange}
      />
      <ReservedRow
        project={project}
        service={service}
        container={container}
        name={name}
        onChange={onChange}
      />
    </>
  )
}

function LimitRow({
  amounts,
  limit,
  name,
  exceeded,
  hint,
  onChange,
}: {
  amounts: TypedAmounts
  limit: "cpuLimit" | "memoryLimit"
  name?: string
  exceeded?: number
  hint: ReactNode
  onChange: (patch: Partial<TypedAmounts>) => void
}) {
  const t = useT()
  const word = useProblemWord()
  const { amount } = useQuantityFormat()
  const problem = amountProblem(amounts, limit)
  const label = t(`form.${limit}`)
  const error =
    exceeded !== undefined ? t("form.memoryMaximum", exactBytes(exceeded).join(" ")) : word(problem)
  return (
    <SettingRow
      label={label}
      container={name}
      hint={hint}
      error={error}
      value={amounts[limit] ? amount(amounts[limit], dimensionOf(limit)) : t("form.unlimited")}
    >
      <AmountInput
        dimension={dimensionOf(limit)}
        aria-label={name ? `${label} ${name}` : label}
        aria-invalid={error !== undefined}
        className="w-full sm:w-28"
        value={amounts[limit]}
        placeholder={t("form.unlimited")}
        onChange={(value) => onChange({ [limit]: value })}
      />
    </SettingRow>
  )
}

/** What the busiest replica uses above its reserved amounts, a sentence for each. */
function useAboveRequest(project: string, service: Service, amounts: Container) {
  const t = useT()
  const { millicores, memory } = useQuantityFormat()
  const sample = busiest(service, useQuery(usageQuery(project)).data).get(amounts.name)
  const cpu = rowWarnings("cpu", amounts, sample, undefined)?.aboveRequest
  const bytes = rowWarnings("bytes", amounts, sample, undefined)?.aboveRequest
  return [
    cpu && t("form.aboveRequestCpu", millicores(cpu.used * 1000), millicores(cpu.request * 1000)),
    bytes && t("form.aboveRequestMemory", memory(bytes.used), memory(bytes.request)),
  ].filter((line) => line !== undefined)
}

function ReservedRow({
  project,
  service,
  container,
  name,
  onChange,
}: {
  project: string
  service: Service
  container: Container
  name?: string
  onChange: (patch: Partial<TypedAmounts>) => void
}) {
  const t = useT()
  const word = useProblemWord()
  const { amount } = useQuantityFormat()
  const [open, setOpen] = useState(false)
  const { cpuRequest, memoryRequest } = container
  const parts = [
    cpuRequest && t("form.reservedCpu", amount(cpuRequest, "cpu")),
    memoryRequest && t("form.reservedMemory", amount(memoryRequest, "bytes")),
  ].filter(Boolean)
  const above = useAboveRequest(project, service, container)
  const problem =
    amountProblem(container, "cpuRequest") ?? amountProblem(container, "memoryRequest")
  const label = t("form.reserved")
  return (
    <SettingRow
      label={label}
      container={name}
      error={word(problem)}
      hint={
        <>
          {parts.length > 0
            ? t("form.reservedEach", t("common.list", parts as string[]))
            : t("form.reservedNone")}
          {above.map((line) => (
            <span key={line} className="block text-warn-strong">
              {line}
            </span>
          ))}
        </>
      }
    >
      <SettingButton
        label={[t("common.edit"), label, name].filter(Boolean).join(" ")}
        onClick={() => setOpen(true)}
      >
        {t("common.edit")}
      </SettingButton>
      {open ? (
        <ReservedDrawer
          project={project}
          service={service}
          container={container}
          onSave={onChange}
          onClose={() => setOpen(false)}
        />
      ) : null}
    </SettingRow>
  )
}

const unset = { cpuRequest: "form.cpuUnset", memoryRequest: "form.memoryUnset" } as const

function ReservedDrawer({
  project,
  service,
  container,
  onSave,
  onClose,
}: {
  project: string
  service: Service
  container: Container
  onSave: (patch: Partial<TypedAmounts>) => void
  onClose: () => void
}) {
  const t = useT()
  const word = useProblemWord()
  return (
    <SettingDrawer
      title={t("form.reserved")}
      description={t("form.reservedHint")}
      initial={container}
      invalid={(value) => amountKeys.some((key: AmountKey) => amountProblem(value, key))}
      onSave={({ cpuRequest, memoryRequest }) => onSave({ cpuRequest, memoryRequest })}
      onClose={onClose}
    >
      {(value, set) => (
        <>
          {(["cpuRequest", "memoryRequest"] as const).map((key) => (
            <FormField
              key={key}
              label={t(`form.${key}`)}
              hint={value[key].trim() === "" ? t(unset[key]) : undefined}
              errors={[word(amountProblem(value, key))]}
            >
              <AmountInput
                dimension={dimensionOf(key)}
                value={value[key]}
                placeholder={t("form.notSet")}
                onChange={(next) => set({ [key]: next })}
              />
            </FormField>
          ))}
          <UsageAdvice project={project} service={service} amounts={value} onUse={set} />
          <LargestNode />
        </>
      )}
    </SettingDrawer>
  )
}

/** What measured use says about the amounts typed: that a replica uses more, what to reserve, or
 * that nothing measures it yet. */
function UsageAdvice({
  project,
  service,
  amounts,
  onUse,
}: {
  project: string
  service: Service
  amounts: Container
  onUse: (next: Partial<TypedAmounts>) => void
}) {
  const t = useT()
  const above = useAboveRequest(project, service, amounts)
  const answer = useQuery(recommendationsQuery(project)).data
  const same = (w: Schemas.WorkloadRef) => w.kind === service.kind && w.name === service.name
  const known = answer && !answer.error ? answer : undefined
  const measured = known?.measured.find((m) => same(m.workload))
  const unmeasured = known?.unmeasured.find((u) => same(u.workload))
  return (
    <>
      {above.map((line) => (
        <Alert key={line} variant="warn" role="note">
          <AlertDescription>{line}</AlertDescription>
        </Alert>
      ))}
      <Suggestion
        project={project}
        suggested={measured?.containers.find((c) => c.container === amounts.name)}
        amounts={amounts}
        onUse={onUse}
      />
      {measured?.containers.length === 0 ? (
        <p className="type-meta text-muted-foreground">{t("form.measuring")}</p>
      ) : null}
      {unmeasured ? (
        <Advice text={t("form.notMeasured")}>
          <StartMeasuring
            project={project}
            workload={unmeasured.workload}
            autoscaler={unmeasured.autoscaler}
          />
        </Advice>
      ) : null}
    </>
  )
}

/** What to reserve, with a button that fills it in, or with the maximum that does not allow it. */
function Suggestion({
  project,
  suggested,
  amounts,
  onUse,
}: {
  project: string
  suggested?: Schemas.SuggestedRequests
  amounts: Container
  onUse: (next: Partial<TypedAmounts>) => void
}) {
  const t = useT()
  const { amount } = useQuantityFormat()
  const maximum = useQuery(usageQuery(project)).data?.maxMemoryLimitBytes ?? undefined
  const suggestion = suggestionFor(suggested, amounts, maximum)
  if (!suggestion) return null
  const { cpu, memory, next, raise, exceeds } = suggestion
  const limits = raise.map((limit) => t(`form.${limit}`))
  const text = t("form.suggestion", cpu && amount(cpu, "cpu"), memory && amount(memory, "bytes"))
  if (exceeds !== undefined)
    return <Advice text={text} blocked={t("form.memoryMaximum", exactBytes(exceeds).join(" "))} />
  if (limits.length > 0)
    return <Advice text={text} blocked={t("form.suggestionAbove", t("common.list", limits))} />
  return (
    <Advice text={text}>
      <Button type="button" size="sm" variant="outline" onClick={() => onUse(next)}>
        {t("form.useSuggestion")}
      </Button>
    </Advice>
  )
}

function Advice({
  text,
  blocked,
  children,
}: {
  text: string
  /** What has to change before the advice can be followed. */
  blocked?: string
  children?: ReactNode
}) {
  return (
    <div className="flex flex-col items-start gap-2 rounded-lg bg-muted p-3 sm:flex-row sm:items-center sm:justify-between">
      <p className="type-meta text-muted-foreground">
        {text}
        {blocked ? <span className="block">{blocked}</span> : null}
      </p>
      {children}
    </div>
  )
}

/** Creates the autoscaler that a service made before the component has none of. */
function StartMeasuring({
  project,
  workload,
  autoscaler,
}: {
  project: string
  workload: Schemas.WorkloadRef
  autoscaler: Schemas.UnmeasuredWorkload["autoscaler"]
}) {
  const t = useT()
  const planner = usePlanner(project)
  const gate = useGate(project, "changeServices")
  return (
    <>
      <GateTip gate={gate}>
        <Button
          type="button"
          size="sm"
          variant="outline"
          onClick={() =>
            planner.plan({
              title: t("title.measure", workload.name),
              changes: [{ op: "create", object: autoscaler }],
              service: workload,
            })
          }
        >
          {t("form.startMeasuring")}
        </Button>
      </GateTip>
      {planner.dialog}
    </>
  )
}

function LargestNode() {
  const t = useT()
  const { cores, memory } = useQuantityFormat()
  const nodes = useQuery(nodesQuery)
  const largest = nodes.data?.items.reduce<Schemas.ResourceList | undefined>(
    (best, node) =>
      !best || (memoryOf(node.allocatable) ?? 0) > (memoryOf(best) ?? 0) ? node.allocatable : best,
    undefined,
  )
  if (!largest) return null
  return (
    <p className="type-meta text-muted-foreground">
      {t("form.largestNode", cores(millicoresOf(largest) ?? 0), memory(memoryOf(largest) ?? 0))}
    </p>
  )
}

/** The name Zeabur shows for the service. */
export function DisplayNameRow({ service }: { service: Service }) {
  const t = useT()
  const readOnly = useReadOnly()
  const { before, value, set, applied } = useEdit(service.displayName ?? "")
  const fallback = service.appName ?? service.name
  const workload = { kind: service.kind, name: service.name }
  useHold(
    "display-name",
    !readOnly && value.trim() !== before
      ? {
          changes: [
            { op: "setServiceDisplayName", workload, displayName: value.trim() || undefined },
          ],
          said: [saidEdit(t("part.display-name"), before || fallback, value.trim() || fallback)],
          scope: { ops: ["setServiceDisplayName"], workload },
          applied,
        }
      : undefined,
  )
  return (
    <NameRow
      renaming={{ displayName: service.displayName, fallback }}
      value={value}
      onChange={set}
    />
  )
}
