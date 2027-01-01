import type { ReactNode } from "react"
import { useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { storageQuery } from "@/api/queries/storage"
import { AmountInput } from "@/components/amount-input"
import { FormField } from "@/components/form-field"
import { missingRights, Refused, UnreadList } from "@/components/refused"
import { useT, type Translate } from "@/i18n"
import {
  canGrow,
  classNamed,
  offeredClasses,
  someGrow,
  type ProjectStorage,
  type StorageClass,
} from "@/model/storage"
import { Select } from "@zeabur-oss/design-system/components/select"
import { isRefused, unreadError } from "@/lib/status"

export const useStorage = (project: string, enabled = true) =>
  useQuery({ ...storageQuery(project), enabled }).data

/** The size a new disk starts at, once the project's storage is read. */
export const newDiskSize = (storage: ProjectStorage | undefined) => storage?.newDiskSize ?? ""

export const classesUnread = (storage: ProjectStorage | undefined) => unreadError(storage?.classes)

export function kindWord(t: Translate, c: StorageClass): string {
  if (c.kind === "local") return t("storage.kind.local")
  if (c.kind === "replicated") return t("storage.kind.replicated")
  return t("storage.kind.other", c.provisioner)
}

function aboutWords(t: Translate, c: StorageClass): string {
  if (c.kind === "local") return t("storage.about.local")
  if (c.kind === "replicated") return t("storage.about.replicated")
  return t("storage.about.other")
}

/** What the chosen class does with the data, or that the cluster picks none. */
function hintOf(
  t: Translate,
  chosen: StorageClass | undefined,
  { growth, engine }: { growth?: string; engine?: string },
): string {
  if (!chosen) return t("storage.noDefault")
  const { reclaimPolicy } = chosen
  const kept = reclaimPolicy === "Retain"
  return t("common.sentences", [
    aboutWords(t, chosen),
    kept || reclaimPolicy === "Delete" ? t("storage.dataAfterDelete", kept) : undefined,
    growth,
    engine ? t("storage.selfReplicating", engine) : undefined,
  ])
}

/** Whether a new volume on `name` can grow, as a sentence under its size. */
export function growthWords(t: Translate, storage: ProjectStorage | undefined, name?: string) {
  const grows = canGrow(storage, name)
  if (grows === undefined) return t("storage.growUnknown")
  return grows ? t("storage.grows") : t("storage.fixedSize")
}

/** Whether an existing volume on class `name` can grow, and a sentence that says so. */
export function useGrowth(project: string, name: string | null | undefined) {
  const t = useT()
  const storage = useStorage(project)
  const storageClass = classNamed(storage, name)
  const growable = someGrow(storage)
  const fixed = storageClass?.allowExpansion === false
  const description =
    storageClass === undefined
      ? t("storage.growUnknown")
      : fixed
        ? t("storage.fixed", storageClass.name, growable)
        : t("storage.grows")
  return { storageClass, fixed, description }
}

/** Where a new volume goes: the cluster's StorageClasses, the default first, each in plain words.
 * When they were not read, the volume goes on the default and the page says so. */
export function StorageClassField({
  label,
  storage,
  value,
  onChange,
  engine,
  growth = false,
  disabled,
  errors,
}: {
  storage: ProjectStorage | undefined
  label?: ReactNode
  /** The chosen class; `undefined` for the default. */
  value: string | undefined
  onChange: (name: string) => void
  /** A database engine whose instances copy its data themselves: local disks suit it. */
  engine?: string
  /** Say whether a volume on the chosen class can grow later. */
  growth?: boolean
  disabled?: boolean
  errors?: string[]
}) {
  const t = useT()
  const unread = classesUnread(storage)
  if (unread) return <StorageUnread error={unread} growth={growth} />
  const classes = offeredClasses(storage)
  const chosen = classNamed(storage, value)
  if (classes.length === 0) return null
  const fieldLabel = label ?? t("storage.class")
  const hint = hintOf(t, chosen, {
    growth: growth ? growthWords(t, storage, value) : undefined,
    engine: classes.length > 1 ? engine : undefined,
  })
  return (
    <FormField label={fieldLabel} hint={hint} errors={errors}>
      <Select
        size="sm"
        className="w-full"
        value={chosen?.name ?? ""}
        disabled={disabled || (chosen !== undefined && classes.length < 2)}
        onValueChange={onChange}
        items={[
          ...(chosen ? [] : [{ value: "", label: t("storage.choose") }]),
          ...classes.map((c) => ({
            value: c.name,
            label: t("storage.option", kindWord(t, c), c.name, c.default),
          })),
        ]}
      />
    </FormField>
  )
}

/** A volume's size, with what its class allows later. */
export function StorageSizeField({
  label,
  storage,
  storageClass,
  value,
  bad,
  onChange,
}: {
  label: string
  storage: ProjectStorage | undefined
  storageClass?: string
  value: string
  bad: boolean
  onChange: (value: string) => void
}) {
  const t = useT()
  return (
    <FormField
      label={label}
      hint={growthWords(t, storage, storageClass)}
      errors={bad ? [t("storage.problem.badSize")] : []}
    >
      <AmountInput dimension="bytes" value={value} onChange={onChange} />
    </FormField>
  )
}

function StorageUnread({ error, growth }: { error: Schemas.Status; growth: boolean }) {
  const t = useT()
  return (
    <div className="flex flex-col gap-1.5">
      {isRefused(error) ? (
        <Refused
          refusal="unreadable"
          what={t("storage.choosing")}
          missing={missingRights([error])}
          line
        />
      ) : (
        <UnreadList error={error} />
      )}
      <p className="type-meta text-secondary">
        {growth
          ? t("common.sentences", [t("storage.onDefault"), t("storage.growUnknown")])
          : t("storage.onDefault")}
      </p>
    </div>
  )
}
