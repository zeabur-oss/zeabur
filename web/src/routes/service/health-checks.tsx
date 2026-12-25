import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import { reading, type Schemas } from "@/api/client"
import { releasesQuery } from "@/api/queries"
import { FormField } from "@/components/form-field"
import { useHold } from "@/components/plan/draft"
import { useEdit } from "@/components/plan/use-edit"
import { Problem } from "@/components/problem"
import { useT, type Translate } from "@/i18n"
import {
  numbered,
  probeDefaults,
  probeEdit,
  probeKinds,
  probeProblems,
  summaryProbe,
  templateProbe,
  type ProbeKind,
  type ProbeValues,
} from "@/model/probe-edit"
import { endpointsOf, type Network, type Service } from "@/model/service"
import { SettingButton, SettingDrawer, SettingRow, useReadOnly } from "@/components/setting-rows"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

/** The traffic, restart and startup checks of the service's first container. */
export function HealthCheckRows({
  project,
  service,
  network,
}: {
  project: string
  service: Service
  network: Network
}) {
  const t = useT()
  const releases = reading(useQuery(releasesQuery(project, service.kind, service.name)))
  const container = service.containers.find((c) => !c.init)
  if (!container) return null
  if (releases.state === "loading")
    return <SettingRow label={t("form.health")} hint={t("common.loading")} />
  if (releases.state === "failed")
    return (
      <div className="p-4">
        <Problem error={releases.error} />
      </div>
    )
  const template = releases.data.items.find((r) => r.current)?.template
  // The first port the Services reach this workload on, for the HTTP and TCP presets.
  const port = endpointsOf(network, service)[0]?.ports[0]
  const preset = port?.targetPort ?? port?.port
  return probeKinds.map((kind) => (
    <ProbeRow
      key={kind}
      kind={kind}
      current={numbered(
        templateProbe(template, container.name, kind) ?? summaryProbe(container.probes?.[kind]),
        container.ports ?? [],
      )}
      preset={preset === undefined ? undefined : String(preset)}
      workload={{ kind: service.kind, name: service.name }}
      container={container.name}
    />
  ))
}

/** What the check does now: how it asks, how often, and after how many failures it counts. */
function probeWords(t: Translate, probe: ProbeValues): string {
  const { handler, path, port, command, periodSeconds, failureThreshold } = probe
  if (handler === "none") return t("form.probeOff")
  const asks =
    handler === "Exec"
      ? command
      : handler === "HTTPGet"
        ? t("form.probeAsks", `HTTP ${path || "/"}`, port)
        : t("form.probeAsks", handler === "GRPC" ? "gRPC" : "TCP", port)
  return t(
    "form.probeNow",
    asks,
    periodSeconds || probeDefaults.periodSeconds,
    failureThreshold || probeDefaults.failureThreshold,
  )
}

function ProbeRow({
  kind,
  current,
  preset,
  workload,
  container,
}: {
  kind: ProbeKind
  current: ProbeValues
  preset?: string
  workload: Schemas.WorkloadRef
  container: string
}) {
  const t = useT()
  const readOnly = useReadOnly()
  const { before, value: values, set, applied } = useEdit(current)
  const [open, setOpen] = useState(false)
  const label = t(`form.probe.${kind}`)
  const edit = readOnly ? undefined : probeEdit(before, values)
  useHold(
    `probe:${kind}`,
    edit
      ? {
          changes: [{ op: "probe", workload, container, probe: kind, ...edit }],
          said: [t("draft.fromTo", label, probeWords(t, before), probeWords(t, values))],
          scope: { ops: ["probe"], workload, probe: kind },
          applied,
        }
      : undefined,
  )
  return (
    <SettingRow
      label={label}
      hint={
        <>
          {t(`form.probeEffect.${kind}`)}
          <span className="block">{probeWords(t, values)}</span>
        </>
      }
    >
      <SettingButton label={`${t("common.edit")} ${label}`} onClick={() => setOpen(true)}>
        {t("common.edit")}
      </SettingButton>
      {open ? (
        <SettingDrawer
          title={label}
          description={t(`form.probeEffect.${kind}`)}
          initial={values}
          invalid={(value) => Object.values(probeProblems(value)).some(Boolean)}
          onSave={set}
          onClose={() => setOpen(false)}
        >
          {(value, set, tried) => (
            <ProbeFields
              value={value}
              set={set}
              tried={tried}
              preset={preset}
              grpc={current.handler === "GRPC"}
            />
          )}
        </SettingDrawer>
      ) : null}
    </SettingRow>
  )
}

interface FieldsProps {
  value: ProbeValues
  set: (patch: Partial<ProbeValues>) => void
  tried: boolean
  preset?: string
}

function ProbeFields({
  grpc,
  ...props
}: FieldsProps & {
  /** Offered only for a check that has it already. */
  grpc: boolean
}) {
  const t = useT()
  const { value, set, preset } = props
  return (
    <>
      <FormField label={t("form.probeCheck")}>
        <Select<ProbeValues["handler"]>
          size="sm"
          value={value.handler}
          onValueChange={(handler) => set({ handler })}
          items={[
            { value: "none", label: t("form.probeNone") },
            { value: "HTTPGet", label: "HTTP GET" },
            { value: "TCPSocket", label: "TCP" },
            { value: "Exec", label: t("form.probeExec") },
            ...(grpc ? [{ value: "GRPC" as const, label: "gRPC" }] : []),
          ]}
        />
      </FormField>
      {preset && value.handler === "none" ? (
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="self-start"
          onClick={() => set({ handler: "HTTPGet", path: "/", port: preset })}
        >
          {t("form.probePreset", preset)}
        </Button>
      ) : null}
      {value.handler === "none" ? null : (
        <>
          {value.handler === "Exec" ? <CommandField {...props} /> : <AddressFields {...props} />}
          <TimingFields {...props} />
        </>
      )}
    </>
  )
}

function CommandField({ value, set, tried }: FieldsProps) {
  const t = useT()
  const problem = probeProblems(value).command
  return (
    <FormField
      label={t("form.probeCommand")}
      errors={tried && problem ? [t(`form.probeCommand.${problem}`)] : []}
    >
      <Textarea
        size="sm"
        mono
        rows={1}
        value={value.command}
        placeholder="cat /tmp/ready"
        onChange={(event) => set({ command: event.target.value })}
      />
    </FormField>
  )
}

function AddressFields({ value, set, tried, preset }: FieldsProps) {
  const t = useT()
  return (
    <>
      {value.handler === "HTTPGet" ? (
        <FormField label={t("form.probePath")}>
          <Input
            size="sm"
            mono
            value={value.path}
            placeholder="/healthz"
            onChange={(event) => set({ path: event.target.value })}
          />
        </FormField>
      ) : null}
      <FormField
        label={t("form.probePort")}
        errors={tried && probeProblems(value).port ? [t("form.badNumber")] : []}
      >
        <Input
          size="sm"
          mono
          inputMode="numeric"
          value={value.port}
          placeholder={preset ?? "8080"}
          onChange={(event) => set({ port: event.target.value })}
        />
      </FormField>
    </>
  )
}

const timing = [
  ["periodSeconds", "form.probePeriod"],
  ["failureThreshold", "form.probeFailures"],
] as const

function TimingFields({ value, set }: FieldsProps) {
  const t = useT()
  const problems = probeProblems(value)
  return (
    <div className="grid grid-cols-2 items-start gap-4">
      {timing.map(([key, label]) => (
        <FormField key={key} label={t(label)} errors={problems[key] ? [t("form.badNumber")] : []}>
          <Input
            size="sm"
            mono
            inputMode="numeric"
            value={value[key]}
            placeholder={probeDefaults[key]}
            onChange={(event) => set({ [key]: event.target.value })}
          />
        </FormField>
      ))}
    </div>
  )
}
