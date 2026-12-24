import type { ReactNode } from "react"

import type { Check } from "@/components/add/check"
import { FoldedFields } from "@/components/add/create-form"
import { ConnectionVariables, UsedBy, type useNewConnections } from "@/components/connect"
import { NameField } from "@/components/form-field"
import { useT } from "@/i18n"

/** What a new database and a new object store both ask after their size: a name, the services that
 * will use it, and under More, how those read it and the store's own settings (`children`). */
export function StoreFields({
  name,
  nameError,
  onName,
  connections,
  check,
  children,
}: {
  name: string
  nameError?: string
  onName: (name: string) => void
  connections: ReturnType<typeof useNewConnections>
  check: Check
  children: ReactNode
}) {
  const t = useT()
  return (
    <>
      <NameField label={t("db.field.name")} error={nameError} value={name} onChange={onName} />
      <UsedBy {...connections.fieldProps} />
      <FoldedFields refused={check.tried && !!connections.problem}>
        <ConnectionVariables {...connections.fieldProps} tried={check.tried} />
        {children}
      </FoldedFields>
    </>
  )
}
