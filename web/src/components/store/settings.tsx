// What the settings of a database and of an object store share: the disk, the name and deletion,
// and the bar that holds the edits.
import { useQuery } from "@tanstack/react-query"
import { useBlocker } from "@tanstack/react-router"
import type { ReactNode } from "react"
import { useState } from "react"

import { volumesQuery } from "@/api/queries/storage"
import { AmountInput } from "@/components/amount-input"
import { placeWords, useRoom } from "@/components/disks/words"
import { FormField } from "@/components/form-field"
import { GateNote, type Gate } from "@/components/gate"
import { LeaveDialog } from "@/components/leave-dialog"
import { useEdit } from "@/components/plan/use-edit"
import { ManagedNote, NameRow, type Renaming } from "@/components/rename"
import {
  ReadOnlySettings,
  SettingButton,
  SettingDrawer,
  SettingRow,
  SettingRows,
  SettingsGroup,
  useReadOnly,
} from "@/components/setting-rows"
import { kindWord, useGrowth, useStorage } from "@/components/storage-class"
import { useI18n, useT, type Translate } from "@/i18n"
import { formatDate } from "@/lib/format"
import { useQuantityFormat } from "@/lib/quantity"
import { listItems } from "@/lib/status"
import { storageProblem } from "@/model/database-settings"
import { ownedDisk } from "@/model/project-disks"
import type { StorageClass } from "@/model/storage"
import { Button } from "@zeabur-oss/design-system/components/button"
import { DraftBar } from "@zeabur-oss/design-system/components/draft-bar"

/** Several settings edited together: none is edited once all are back to what they were. */
export function useEdits<Values extends object>(now: Values) {
  const { before, value, set, reset } = useEdit(now)
  const change = (patch: Partial<Values>) => {
    const next = { ...value, ...patch }
    const same = (Object.keys(next) as (keyof Values)[]).every((key) => next[key] === before[key])
    if (same) reset()
    else set(next)
  }
  return { before, value, change, reset }
}

/** Why the settings show as text: another tool manages them, or the person may not change them. */
export const WhyFixed = ({ tool, gate }: { tool: Renaming["tool"]; gate: Gate }) =>
  tool ? <ManagedNote tool={tool} /> : <GateNote gate={gate} />

/** What the review says: the bar's lines, as the draft itself may write the whole object. */
export const summaryOf = (t: Translate, said: string[]) => ({
  lines: said,
  action: said.length > 1 ? t("action.applyMany", said.length) : t("plan.apply"),
})

interface Owned {
  claims: string[]
  storageClass?: string | null
  /** The size each disk asks for now. */
  storage?: string | null
}

/** How much room the disks of a database or store have, and where they are. */
export function useOwnedDisk(project: string, owned: Owned) {
  const storage = useStorage(project)
  const volumes = useQuery({ ...volumesQuery(project), enabled: owned.claims.length > 0 }).data
  return ownedDisk(storage, listItems(volumes?.volumes) ?? [], owned)
}

/** The disk: how much is used and where it is, and its size, or why that is fixed. */
export function DiskGroup({
  project,
  owned,
  label,
  fixed,
  value,
  onChange,
}: {
  project: string
  owned: Owned
  /** Names the size in the drawer. */
  label: string
  /** Why the operator cannot grow it, whatever its storage allows. */
  fixed?: string
  value: string
  onChange: (value: string) => void
}) {
  const t = useT()
  const readOnly = useReadOnly()
  const disk = useOwnedDisk(project, owned)
  const { room, detail, note } = useRoom()(disk)
  const growth = useGrowth(project, owned.storageClass)
  const [open, setOpen] = useState(false)
  const place = disk.place && placeWords(t, disk.place)
  // A disk without a limit already names its server, with how full that is.
  const said = [room, disk.unlimited ? detail : place].filter((part) => part !== undefined)
  const reason = fixed ?? (growth.fixed ? growth.description : undefined)
  const lines = [t("disk.about", said), reason, note].filter(Boolean)
  return (
    <SettingsGroup title={t("disk.title")}>
      <SettingRows id="storage">
        <SettingRow
          label={t("disk.fact.room")}
          hint={
            readOnly
              ? undefined
              : lines.map((line) => (
                  <span key={line} className="block">
                    {line}
                  </span>
                ))
          }
          value={t("disk.about", said)}
        >
          {reason ? null : (
            <SettingButton
              label={`${t("common.edit")} ${t("disk.title")}`}
              onClick={() => setOpen(true)}
            >
              {t("common.edit")}
            </SettingButton>
          )}
        </SettingRow>
      </SettingRows>
      {open ? (
        <SizeDrawer
          label={label}
          asked={owned.storage}
          storageClass={growth.storageClass}
          value={value}
          onChange={onChange}
          onClose={() => setOpen(false)}
        />
      ) : null}
    </SettingsGroup>
  )
}

function SizeDrawer({
  label,
  asked,
  storageClass,
  value,
  onChange,
  onClose,
}: {
  label: string
  /** The size each disk asks for now. */
  asked?: string | null
  storageClass?: StorageClass
  value: string
  onChange: (value: string) => void
  onClose: () => void
}) {
  const t = useT()
  const { amount } = useQuantityFormat()
  const wordOf = {
    shrink: t("db.storage.shrink", amount(asked, "bytes")),
    invalid: t("db.storage.invalid"),
  }
  return (
    <SettingDrawer
      title={t("disk.title")}
      initial={{ size: value }}
      invalid={({ size }) => storageProblem(asked, size) !== undefined}
      onSave={({ size }) => onChange(size.trim())}
      onClose={onClose}
    >
      {({ size }, set, tried) => {
        const problem = tried ? storageProblem(asked, size) : undefined
        return (
          <FormField
            label={label}
            hint={
              storageClass
                ? t("storage.option", kindWord(t, storageClass), storageClass.name, false)
                : undefined
            }
            errors={[problem && wordOf[problem]]}
          >
            <AmountInput dimension="bytes" value={size} onChange={(next) => set({ size: next })} />
          </FormField>
        )
      }}
    </SettingDrawer>
  )
}

/** The name Zeabur shows, when it was created, and deleting it. */
export function NameAndDeletion({
  renaming,
  createdAt,
  name,
  onName,
  remove,
  children,
}: {
  renaming: Renaming
  createdAt?: string | null
  name: string
  onName: (name: string) => void
  /** Left out for what Zeabur does not delete. */
  remove?: { label: string; hint: string; onDelete: () => void }
  children?: ReactNode
}) {
  const { t, locale } = useI18n()
  const readOnly = useReadOnly()
  const deletes = remove !== undefined && !readOnly
  return (
    <SettingsGroup title={t(deletes ? "settings.group.nameAndDelete" : "settings.group.name")}>
      <SettingRows id="display-name">
        <NameRow renaming={renaming} value={name} onChange={onName} />
      </SettingRows>
      {createdAt ? (
        <ReadOnlySettings value>
          <SettingRow label={t("settings.createdAt")} value={formatDate(createdAt, locale)} />
        </ReadOnlySettings>
      ) : null}
      {children}
      {deletes ? (
        <SettingRow label={remove.label} hint={remove.hint}>
          <Button variant="secondary-destructive" size="sm" onClick={remove.onDelete}>
            {remove.label}
          </Button>
        </SettingRow>
      ) : null}
    </SettingsGroup>
  )
}

/** The edits that wait, in words, and their apply. Leaving the page asks first. */
export function EditBar({
  said,
  effect,
  blocked,
  onDiscard,
  onApply,
}: {
  said: string[]
  /** What applying them does to what runs. */
  effect?: string
  /** Why they cannot be reviewed yet. */
  blocked?: string
  onDiscard: () => void
  /** With `details`, shows the plan first. */
  onApply: (details?: boolean) => void
}) {
  const t = useT()
  const leaving = useBlocker({
    shouldBlockFn: ({ current, next }) => said.length > 0 && current.pathname !== next.pathname,
    enableBeforeUnload: () => said.length > 0,
    withResolver: true,
  })
  const [first] = said
  if (first === undefined) return null
  const alone = said.length === 1
  return (
    <div className="sticky bottom-3 z-10">
      <DraftBar
        label={alone ? first : t("draft.count", said.length)}
        detail={
          <>
            {alone ? null : t("common.list", said)}
            <span className="block whitespace-normal">
              {effect}{" "}
              <Button variant="link" size="xs" onClick={() => onApply(true)}>
                {t("refused.details")}
              </Button>
            </span>
          </>
        }
        blocked={blocked}
        actions={
          <>
            <Button variant="ghost" size="sm" onClick={onDiscard}>
              {t("draft.discard")}
            </Button>
            <Button size="sm" onClick={() => onApply()} disabled={blocked !== undefined}>
              {t("plan.apply")}
            </Button>
          </>
        }
      />
      {leaving.status === "blocked" ? (
        <LeaveDialog onStay={leaving.reset} onLeave={leaving.proceed}>
          {t("draft.leaveBody", said.length)}
        </LeaveDialog>
      ) : null}
    </div>
  )
}
