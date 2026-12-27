import ClockCounterClockwiseIcon from "~icons/ph/clock-counter-clockwise"
import EyeIcon from "~icons/ph/eye"
import EyeSlashIcon from "~icons/ph/eye-slash"
import LockSimpleIcon from "~icons/ph/lock-simple"
import { type Problem as ProblemBody, type Schemas } from "@/api/client"
import { Hint } from "@/components/bits"
import { GateTip } from "@/components/gate"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Spinner } from "@zeabur-oss/design-system/components/spinner"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useT, type Translate } from "@/i18n"
import type { KeyRef } from "@/model/env-edit"
import type { Gate } from "@/components/gate"

type Revealed = Record<string, Schemas.SecretValue>

export interface SecretState {
  values?: Revealed
  pending?: boolean
  problem?: ProblemBody
}

type Source = Schemas.ValueSource

export function PendingMark({ pending }: { pending: Schemas.PendingRestart }) {
  const t = useT()
  return (
    <Tooltip content={t("env.pendingRestartDetail", pending.pod)}>
      <span className="flex items-center gap-1 text-xs text-warn-strong">
        <ClockCounterClockwiseIcon className="size-3.5" aria-hidden="true" />
        <span className="sr-only">{t("env.pendingRestart")}</span>
      </span>
    </Tooltip>
  )
}

export function Masked() {
  return (
    // oxlint-disable-next-line ui/no-banned-class -- the bullets are spaced so their count reads at a glance
    <span className="type-mono tracking-widest text-muted-foreground" translate="no">
      ••••••••
    </span>
  )
}

const fieldWords = {
  "metadata.name": "vars.field.podName",
  "metadata.namespace": "vars.field.namespace",
  "status.podIP": "vars.field.podIP",
  "status.hostIP": "vars.field.hostIP",
  "spec.nodeName": "vars.field.nodeName",
  "spec.serviceAccountName": "vars.field.serviceAccount",
  "limits.cpu": "vars.field.cpuLimit",
  "limits.memory": "vars.field.memoryLimit",
  "requests.cpu": "vars.field.cpuRequest",
  "requests.memory": "vars.field.memoryRequest",
} as const

type FieldKey = (typeof fieldWords)[keyof typeof fieldWords]

export function sourceWords(t: Translate, source: Source, whole = false): string {
  const name = source.name ?? ""
  switch (source.kind) {
    case "Secret":
      return whole || !source.key
        ? t("vars.allOfSecret", name)
        : t("vars.inSecret", name, source.key)
    case "ConfigMap":
      return whole || !source.key
        ? t("vars.allOfConfig", name)
        : t("vars.inConfig", name, source.key)
    case "PodField":
    case "ResourceField": {
      const path = source.fieldPath ?? ""
      const key = (fieldWords as Record<string, FieldKey | undefined>)[path]
      return key ? t(key) : t("vars.field.other", path)
    }
    case "File":
      return t("vars.fromFile", source.fieldPath ?? name)
    case "Literal":
      return ""
  }
}

/** Shows or hides the values of one Secret; a lock when the person may not read Secrets. */
export function SecretToggle({
  name,
  state,
  locked,
  gate,
  onReveal,
  onHide,
}: {
  name: string
  state: SecretState | undefined
  locked: boolean
  gate: Gate
  onReveal: () => void
  onHide: () => void
}) {
  const t = useT()
  if (state?.values)
    return (
      <Button
        variant="muted"
        size="icon-xs"
        aria-label={t("vars.hide", name)}
        title={t("vars.hide", name)}
        onClick={onHide}
      >
        <EyeSlashIcon aria-hidden="true" />
      </Button>
    )
  if (locked)
    return (
      <Hint label={t("vars.lockedHint")} icon={LockSimpleIcon}>
        {t("vars.lockedHint")}
      </Hint>
    )
  return (
    <GateTip gate={gate}>
      <Button
        variant="muted"
        size="icon-xs"
        aria-label={t("vars.reveal", name)}
        title={t("vars.reveal", name)}
        disabled={state?.pending}
        onClick={onReveal}
      >
        {state?.pending ? <Spinner /> : <EyeIcon aria-hidden="true" />}
      </Button>
    </GateTip>
  )
}

/** Whether a Secret or ConfigMap of the project exists. One that a variable reads is taken to exist
 * while the ConfigMaps are not read, so an edit never makes it anew. */
export const existsIn =
  (secrets: ReadonlySet<string>, configMaps: ReadonlyMap<string, unknown> | undefined) =>
  (kind: KeyRef["kind"], name: string) =>
    kind === "Secret" ? secrets.has(name) : (configMaps?.has(name) ?? true)

/** A key's value, when known: a Secret's once it is shown. */
export const keyValueOf =
  (
    secrets: Readonly<Record<string, SecretState>>,
    configMaps: ReadonlyMap<string, Readonly<Record<string, string>> | null | undefined>,
  ) =>
  (ref: KeyRef) =>
    ref.kind === "Secret"
      ? secrets[ref.name]?.values?.[ref.key]?.value
      : configMaps.get(ref.name)?.[ref.key]
