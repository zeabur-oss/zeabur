// The drawer that restores a project from a backup into a new project while the original runs, or
// under its own name once the original is gone, both without domains. Its plan follows.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import { isUnread, type Schemas } from "@/api/client"
import { backupHoldsQuery } from "@/api/queries"
import { rules } from "@/api/rules"
import { FormField, NameField } from "@/components/form-field"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { Steps } from "@/components/restore-form"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { StatusDot } from "@/components/status"
import { useI18n, useT, type Translate } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { chosenPoint, rowsOfBackup, type ProjectRow } from "@/model/cluster-backup-page"
import { restoredName } from "@/model/database-restore"
import { restoreProblem } from "@/model/restore-copy"
import type { OnPlan } from "@/routes/cluster/backup-plan"
import { Select } from "@zeabur-oss/design-system/components/select"

const NAMESPACE_MAX = rules["BackupsPlanRequest.restore.into"].maxLength

/** From a project's row, or from one backup of the history. */
export interface RestoreStart {
  project?: string
  backup?: string
}

interface Form {
  project: string
  backup?: string
  into?: string
}

/** The projects the start can restore: those of the chosen backup, however old it is, else all that
 * have one. */
function useChoices(rows: ProjectRow[], start: RestoreStart) {
  const one = useQuery({
    ...backupHoldsQuery(start.backup ?? ""),
    enabled: start.backup !== undefined,
  })
  const held = one.data ? rowsOfBackup(rows, one.data) : []
  const choices = start.backup ? held : rows.filter((r) => r.points.length > 0)
  return { one, choices }
}

/** What the form holds after the person's picks. */
function useRestore(rows: ProjectRow[], start: RestoreStart) {
  const [form, setForm] = useState<Form>(() => ({
    project: start.project ?? "",
    backup: start.backup,
  }))
  const { one, choices } = useChoices(rows, start)
  const row =
    choices.find((r) => r.project === form.project) ??
    (choices.length === 1 ? choices[0] : undefined)
  const point = row && chosenPoint(row.points, form.backup)
  const exists = !!row && !row.deleted
  const into = form.into ?? (exists ? restoredName(row.project, new Date(), NAMESPACE_MAX) : "")
  return {
    one,
    choices,
    row,
    chosen: form.backup,
    point,
    exists,
    into,
    set: (patch: Partial<Form>) => setForm((f) => ({ ...f, ...patch })),
  }
}

/** What happens, in order. */
function steps(t: Translate, row: ProjectRow, into: string, files: boolean): string[] {
  const restored = t(files ? "clusterBackups.form.copy" : "clusterBackups.form.copyNoFiles")
  return row.deleted
    ? [
        t("clusterBackups.form.recreate", row.project),
        restored,
        t("clusterBackups.form.domainsGone"),
      ]
    : [
        t("clusterBackups.form.create", into, row.project),
        t("clusterBackups.form.pause", restored),
        t("clusterBackups.form.domains"),
      ]
}

export function RestoreDrawer({
  rows,
  start,
  onPlan,
  onClose,
}: {
  rows: ProjectRow[]
  start: RestoreStart
  onPlan: OnPlan
  onClose: () => void
}) {
  const t = useT()
  const form = useRestore(rows, start)
  const { row, point, exists, into } = form
  const [tried, setTried] = useState(false)
  const taken = isTaken(rows, row, into)
  const review = () => {
    setTried(true)
    if (!row || !point || taken) return
    onClose()
    onPlan(
      { op: "restore", backup: point.backup, namespace: row.project, ...(exists ? { into } : {}) },
      t("clusterBackups.plan.copy", row.project),
      t("restore.start"),
    )
  }
  return (
    <FormDrawer
      onClose={onClose}
      title={t("restore.title", start.project ?? row?.project ?? t("clusterBackups.form.aProject"))}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={review}
          disabled={!row || !point}
          label={t("restore.start")}
        />
      }
    >
      <ReviewForm onReview={review}>
        {start.project ? null : <ProjectOfBackup {...form} />}
        <Chosen {...form} error={tried && taken} />
      </ReviewForm>
    </FormDrawer>
  )
}

const isTaken = (rows: ProjectRow[], row: ProjectRow | undefined, into: string) =>
  !!row &&
  !row.deleted &&
  !!restoreProblem(
    row.project,
    into,
    rows.filter((r) => !r.deleted).map((r) => ({ name: r.project })),
  )

type Restoring = ReturnType<typeof useRestore>

/** Which project of the chosen backup to restore, once the backup is searched. */
function ProjectOfBackup(form: Restoring) {
  const t = useT()
  const { one, choices } = form
  if (isUnread(one)) return <Problem error={one.error} />
  if (one.isLoading) return <LoadingRows label={t("clusterBackups.restoreFrom")} rows={1} />
  return (
    <>
      {choices.length > 0 ? (
        <ProjectField {...form} />
      ) : (
        !one.data?.errors.length && (
          <p className="type-body text-secondary">{t("clusterBackups.form.noProjects")}</p>
        )
      )}
      {(one.data?.errors ?? []).map((e) => (
        <p key={e.message} className="type-meta text-secondary">
          {t("clusterBackups.table.deletedUnread", e.message ?? "")}
        </p>
      ))}
    </>
  )
}

function ProjectField({ choices, row, set }: Restoring) {
  const t = useT()
  return (
    <FormField label={t("clusterBackups.restoreFrom")}>
      <Select
        size="sm"
        className="w-full"
        translate="no"
        value={row?.project ?? ""}
        onValueChange={(project) => set({ project, into: undefined })}
        items={[
          ...(row ? [] : [{ value: "", label: t("clusterBackups.chooseProject") }]),
          ...choices.map((c) => ({
            value: c.project,
            label: c.deleted ? t("clusterBackups.deletedChoice", c.project) : c.project,
          })),
        ]}
      />
    </FormField>
  )
}

/** Once a project is chosen: when to go back to, its new name, and what happens. */
function Chosen({ row, chosen, point, exists, into, set, error }: Restoring & { error: boolean }) {
  const t = useT()
  if (!row) return null
  const when = (
    <PointField
      row={row}
      backup={point?.backup ?? chosen ?? ""}
      gone={!point}
      onPick={(backup) => set({ backup })}
    />
  )
  if (!point) return when
  return (
    <>
      {when}
      <p className="type-meta text-secondary">{sourceWords(t, point)}</p>
      {exists ? (
        <NameField
          label={t("clusterBackups.copyName")}
          error={error ? t("clusterBackups.problem.intoTaken") : undefined}
          value={into}
          onChange={(value) => set({ into: value })}
        />
      ) : null}
      <NotBack row={row} point={point} />
      <Steps lines={steps(t, row, into, point.fsBackup)} />
    </>
  )
}

function sourceWords(t: Translate, point: Schemas.ProjectRestorePoint) {
  const location = point.location ?? t("clusterBackups.locationUnread")
  return [
    location,
    point.schedule && [t("clusterBackups.schedule"), point.schedule].join(t("common.gap")),
  ]
    .filter(Boolean)
    .join(t("common.sep"))
}

function PointField({
  row,
  backup,
  gone,
  onPick,
}: {
  row: ProjectRow
  backup: string
  gone: boolean
  onPick: (backup: string) => void
}) {
  const { t, locale } = useI18n()
  return (
    <FormField label={t("restore.when")} errors={gone ? [t("clusterBackups.form.backupGone")] : []}>
      <Select
        size="sm"
        className="w-full"
        value={backup}
        onValueChange={onPick}
        items={[
          // It stays in the list: without its item, the select takes another one by itself.
          ...(gone ? [{ value: backup, label: t("clusterBackups.form.chooseBackup") }] : []),
          ...row.points.map((p) => ({
            value: p.backup,
            label: p.partial
              ? t("clusterBackups.table.partial", formatDayTime(p.at, locale))
              : formatDayTime(p.at, locale),
          })),
        ]}
      />
    </FormField>
  )
}

/** What the new project will not have. */
function NotBack({ row, point }: { row: ProjectRow; point: Schemas.ProjectRestorePoint }) {
  const t = useT()
  const notes = [
    row.missing.length > 0
      ? {
          title: t("clusterBackups.form.missing", t("common.list", row.missing)),
          body: t("clusterBackups.form.missingBody"),
        }
      : undefined,
    point.fsBackup
      ? undefined
      : { title: t("clusterBackups.form.noFiles"), body: t("clusterBackups.form.noFilesBody") },
    point.partial ? { title: t("clusterBackups.form.partial"), body: undefined } : undefined,
  ].filter((note) => note !== undefined)
  return (
    <>
      {notes.map((note) => (
        <div
          key={note.title}
          className="flex flex-col gap-1 rounded-md border border-main px-3 py-2.5 type-body"
        >
          <span className="flex items-center gap-2 font-medium text-main">
            <StatusDot health="warn" />
            {note.title}
          </span>
          {note.body ? <span className="text-secondary">{note.body}</span> : null}
        </div>
      ))}
      {point.fsBackup ? (
        <p className="type-body text-secondary">{t("clusterBackups.form.checkFiles")}</p>
      ) : null}
    </>
  )
}
