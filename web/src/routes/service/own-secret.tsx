import { useQuery } from "@tanstack/react-query"
import LockSimpleIcon from "~icons/ph/lock-simple"
import LockSimpleOpenIcon from "~icons/ph/lock-simple-open"

import { projectQuery } from "@/api/queries"

import { useT } from "@/i18n"
import type { EnvRow } from "@/model/env-edit"
import { ownSecret } from "@/model/secret-variables"
import type { Service } from "@/model/service"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

export type OwnSecretState = ReturnType<typeof useOwnSecret>

/** The service's own Secret, `<service>-env`: whether it exists, the regular container that
 * reads it (or would), the import that reads it, and the keys the editor shows as rows: from
 * the import, or from the `revealed` values. */
export function useOwnSecret(
  project: string,
  service: Service,
  revealed: Readonly<Record<string, { values?: Readonly<Record<string, unknown>> }>>,
) {
  const name = ownSecret(service.name)
  const exists = (useQuery(projectQuery(project)).data?.resources ?? []).some(
    (r) => r.kind === "Secret" && r.name === name,
  )
  const regular = service.containers.filter((c) => !c.init)
  const reads = (c: Service["containers"][number]) =>
    c.importedEnv.find((i) => i.source.kind === "Secret" && i.source.name === name)
  const container = regular.find((c) => reads(c)) ?? regular[0]
  const read = container ? reads(container) : undefined
  const prefix = read?.prefix || undefined
  const values = revealed[name]?.values
  return {
    name,
    exists,
    container: container?.name ?? "",
    read,
    /** A prefix would give the container other names than the rows show. */
    prefix,
    /** Unknown with a prefix, or when neither the import nor the values name them. */
    keys: !read
      ? []
      : prefix
        ? undefined
        : (read.keys ?? (values ? Object.keys(values) : undefined)),
  }
}

/** Moves a row of the Secret's container between its `env` and the Secret. A hidden row moves
 * once its value is known. */
export function LockToggle({
  row,
  own,
  onChange,
}: {
  row: EnvRow
  own: OwnSecretState
  onChange: (on: boolean) => void
}) {
  const t = useT()
  if (row.container !== own.container) return null
  const name = row.name
  const secret = own.name
  const on = Boolean(row.secret)
  const blocked = own.prefix
    ? t("vars.secretPrefixed", own.container, own.name, own.prefix)
    : row.hidden
      ? t("vars.lockHidden")
      : undefined
  const Icon = on ? LockSimpleIcon : LockSimpleOpenIcon
  const button = (
    <Button
      variant={on ? "outline" : "muted"}
      size="icon-xs"
      aria-label={t("vars.lock", name || t("vars.name"))}
      aria-pressed={on}
      disabled={blocked !== undefined}
      onClick={() => onChange(!on)}
    >
      <Icon aria-hidden="true" />
    </Button>
  )
  if (blocked)
    return (
      <Tooltip content={blocked}>
        <span className="inline-flex" tabIndex={0}>
          {button}
          <span className="sr-only">{blocked}</span>
        </span>
      </Tooltip>
    )
  return <Tooltip content={on ? t("vars.lockOn", secret) : t("vars.lockOff")}>{button}</Tooltip>
}
