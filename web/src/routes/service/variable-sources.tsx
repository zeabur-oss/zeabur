import type { ReactNode } from "react"
import ClockCounterClockwiseIcon from "~icons/ph/clock-counter-clockwise"
import EyeIcon from "~icons/ph/eye"
import EyeSlashIcon from "~icons/ph/eye-slash"
import FileTextIcon from "~icons/ph/file-text"
import KeyIcon from "~icons/ph/key"
import LockSimpleIcon from "~icons/ph/lock-simple"

import { type Problem as ProblemBody, type Schemas } from "@/api/client"
import { CopyButton } from "@/components/bits"
import { GateTip } from "@/components/gate"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Spinner } from "@zeabur-oss/design-system/components/spinner"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useT, type Translate } from "@/i18n"
import { cn } from "@/lib/utils"
import type { KeyRef } from "@/model/env-edit"
import { importedKeys, type ImportedKey } from "@/model/imported-keys"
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
    <span className="font-mono text-xs tracking-widest text-muted-foreground" translate="no">
      ••••••••
    </span>
  )
}

/** Where a value comes from: for a config file or secret, its key and name, opening it to edit. */
export function SourceLink({
  source,
  variable,
  whole = false,
  onOpen,
}: {
  source: Source
  /** The variable's own name; a key of the same name is not repeated. */
  variable?: string
  whole?: boolean
  onOpen: (kind: "ConfigMap" | "Secret", name: string) => void
}) {
  const t = useT()
  const words = sourceWords(t, source, whole)
  const kind = source.kind
  const name = source.name
  if ((kind !== "ConfigMap" && kind !== "Secret") || !name)
    return <span className="truncate text-xs text-secondary">{words}</span>
  const key = !whole && source.key && source.key !== variable ? source.key : undefined
  const Icon = kind === "Secret" ? KeyIcon : FileTextIcon
  return (
    <Tooltip
      content={
        <span className="flex flex-col">
          <span className="break-all">{words}</span>
          <span className="text-muted-foreground">{t("vars.editThere")}</span>
        </span>
      }
    >
      <Button
        variant="link"
        size="xs"
        className="max-w-full min-w-0 shrink"
        aria-label={words}
        onClick={() => onOpen(kind, name)}
      >
        <Icon className="text-muted-foreground" aria-hidden="true" />
        {key ? (
          <span className="truncate font-mono text-secondary" translate="no">
            {key}
          </span>
        ) : null}
        <span className="min-w-8 truncate text-muted-foreground" translate="no">
          {name}
        </span>
      </Button>
    </Tooltip>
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
      <span className="inline-flex size-control-xs shrink-0 items-center justify-center text-muted-foreground">
        <LockSimpleIcon className="size-3.5" aria-hidden="true" />
      </span>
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

/** The variables a container reads from ConfigMaps or from Secrets, container by container. */
export function objectRows<
  E extends { container: string; env: Schemas.EnvVar },
  I extends { container: string; imported: Schemas.ImportedEnv },
>(containers: { name: string }[], objects: E[], imported: I[], kind: "ConfigMap" | "Secret") {
  return containers.flatMap((c) => [
    ...objects
      .filter((o) => o.container === c.name && o.env.source.kind === kind)
      .map((o) => ({ ...o, imported: undefined })),
    ...imported
      .filter((o) => o.container === c.name && o.imported.source.kind === kind)
      .map((o) => ({ ...o, env: undefined })),
  ])
}

/** One `envFrom` import: a line naming the source, then each variable it gives. */
export function ImportedGroup({
  unused,
  imported,
  data,
  revealed,
  toggle,
  onOpen,
  stop,
}: {
  /** Why a variable it gives is not used, when another source sets that name. */
  unused: (name: string) => string | undefined
  imported: Schemas.ImportedEnv
  data?: Record<string, string>
  revealed?: Revealed
  toggle: ReactNode
  onOpen: (kind: "ConfigMap" | "Secret", name: string) => void
  stop: ReactNode
}) {
  const t = useT()
  const keys = importedKeys(imported, data, revealed)
  const what = t(imported.source.kind === "Secret" ? "vars.everySecretKey" : "vars.everyConfigKey")
  return (
    <>
      <li className="flex flex-wrap items-center gap-x-2 gap-y-1 pt-2 pb-1">
        <SourceLink source={imported.source} whole onOpen={onOpen} />
        <span className="text-xs text-tertiary">
          {imported.prefix ? t("vars.everyKeyPrefixed", what, imported.prefix) : what}
        </span>
        <span className="ml-auto flex items-center gap-1">
          {imported.pendingRestart ? <PendingMark pending={imported.pendingRestart} /> : null}
          {toggle}
          {stop}
        </span>
      </li>
      {keys ? (
        keys.map((k) => <ImportedKeyRow key={k.key} entry={k} unused={unused(k.name)} />)
      ) : (
        <li className="grid grid-cols-1 items-center gap-x-4 gap-y-1 py-2 sm:grid-cols-variable-actions">
          <span className="text-xs text-muted-foreground">
            {t("vars.keys", imported.keyCount ?? 0)}
          </span>
        </li>
      )}
    </>
  )
}

function ImportedKeyRow({ entry, unused }: { entry: ImportedKey; unused?: string }) {
  const t = useT()
  return (
    <li className="grid grid-cols-1 items-center gap-x-4 gap-y-1 py-2 sm:grid-cols-variable-actions">
      <span
        className={cn(
          "min-w-0 break-all font-mono text-xs font-medium",
          unused && "text-tertiary line-through",
        )}
        translate="no"
      >
        {entry.name}
      </span>
      <span className="flex min-w-0 items-center gap-1">
        {entry.value !== undefined ? (
          <>
            <span className="truncate font-mono text-xs" translate="no">
              {entry.value}
            </span>
            <CopyButton value={entry.value} />
          </>
        ) : entry.binary ? (
          <span className="text-xs text-muted-foreground">{t("data.binary")}</span>
        ) : (
          <Masked />
        )}
      </span>
      {unused ? <span className="text-xs text-tertiary sm:text-right">{unused}</span> : null}
    </li>
  )
}

/** Whether a Secret or ConfigMap of the project exists. */
export const existsIn =
  (secrets: ReadonlySet<string>, configMaps: ReadonlyMap<string, unknown>) =>
  (kind: KeyRef["kind"], name: string) =>
    kind === "Secret" ? secrets.has(name) : configMaps.has(name)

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

/** The key a row reads, with a link to edit it in its Secret or ConfigMap. */
export function RowSource({
  from,
  moved,
  onEdit,
}: {
  from: KeyRef
  /** Moving into the key here: there is nothing to edit there yet. */
  moved?: boolean
  onEdit: () => void
}) {
  const t = useT()
  return (
    <span className="flex min-w-0 items-center gap-2">
      <span className="truncate text-xs text-secondary" translate="no">
        {sourceWords(t, from)}
      </span>
      {moved ? null : (
        <Button variant="link" size="xs" onClick={onEdit}>
          {t(from.kind === "Secret" ? "vars.editInSecret" : "vars.editInConfig")}
        </Button>
      )}
    </span>
  )
}
