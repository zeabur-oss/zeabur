// Backups and restores as one history, newest first. A backup's row holds its contents, its
// download and a restore from it.
import { useState } from "react"
import DotsThreeIcon from "~icons/ph/dots-three"

import type { Schemas } from "@/api/client"
import { EmptyLine } from "@/components/empty-page"
import { ObjectName } from "@/components/backups"
import type { Gate } from "@/components/gate"
import { ListRow } from "@/components/list-row"
import { FormDrawer } from "@/components/plan/plan-drawer"
import { UnreadList } from "@/components/refused"
import { Fact, Facts, Sheet } from "@/components/section"
import { useI18n, useT, type Translate } from "@/i18n"
import { formatDate, formatDayTime, capitalized } from "@/lib/format"
import { useQuantityFormat } from "@/lib/quantity"
import { reasonOf, unreadError } from "@/lib/status"
import { historyOf, type HistoryEntry } from "@/model/cluster-backup-page"
import { outcomeHealth } from "@/model/backup-state"
import { backupDownloadUrl, scopeWords } from "@/model/cluster-backups"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Container } from "@zeabur-oss/design-system/components/container"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import type { Tone } from "@zeabur-oss/design-system/variants/tone"

type Backup = Schemas.VeleroBackup
type Restore = Schemas.VeleroRestore

const SHOWN = 4

/** What went wrong, in everyday words. */
function failureWords(t: Translate, backup: Backup): string | undefined {
  if (backup.failure) return t(`clusterBackups.failure.${backup.failure}`)
  if (backup.error) return t("clusterBackups.history.unreadable")
  return backup.outcome === "failed" ? t("clusterBackups.cause.failedRun") : undefined
}

function useBackupWords() {
  const t = useT()
  return (backup: Backup): string => {
    if (backup.outcome === "succeeded")
      return t(
        "clusterBackups.history.backedUp",
        scopeWords(t, backup, t("clusterBackups.history.allProjects")),
      )
    if (backup.outcome === "running") return t("clusterBackups.cause.running")
    if (backup.outcome === "partiallyFailed") return t("clusterBackups.history.partial")
    return failureWords(t, backup) ?? t("clusterBackups.history.unknown")
  }
}

/** `from` names the backup by its time, when the list still holds it. */
function restoreWords(t: Translate, r: Restore, from: string): string {
  const into = r.into ?? r.namespaces[0] ?? ""
  const words: Record<Schemas.BackupOutcome, () => string> = {
    succeeded: () =>
      t(`clusterBackups.history.${r.resources?.length ? "domains" : "restored"}`, from, into),
    partiallyFailed: () => t("clusterBackups.history.restoredPartly", from, into),
    failed: () => t("clusterBackups.done.failed", into),
    running: () => t("clusterBackups.done.running", into),
    unknown: () => t("clusterBackups.history.unknown"),
  }
  return words[r.outcome]()
}

export function History({
  data,
  gate,
  onRestore,
}: {
  data: Schemas.ClusterBackups
  gate: Gate
  onRestore: (backup: string) => void
}) {
  const t = useT()
  const [all, setAll] = useState(false)
  const [opened, setOpened] = useState<HistoryEntry>()
  const entries = historyOf(data)
  const unread = [unreadError(data.backups), unreadError(data.restores)].filter((e) => !!e)
  return (
    <section aria-label={t("clusterBackups.history.title")} className="flex flex-col gap-2">
      {unread.map((error) => (
        <UnreadList key={error.message} error={error} />
      ))}
      {entries.length === 0 && unread.length > 0 ? null : (
        <Container title={t("clusterBackups.history.title")} variant="list">
          <ul className="flex flex-col divide-y divide-main">
            {entries.length === 0 ? (
              <li>
                <EmptyLine>{t("clusterBackups.none")}</EmptyLine>
              </li>
            ) : null}
            {(all ? entries : entries.slice(0, SHOWN)).map((entry) => (
              <Entry
                key={keyOf(entry)}
                entry={entry}
                source={
                  entry.type === "restore" ? takenOf(entries, entry.restore.backup) : undefined
                }
                gate={gate}
                onOpen={() => setOpened(entry)}
                onRestore={onRestore}
              />
            ))}
          </ul>
          {all || entries.length <= SHOWN ? null : (
            <div className="border-t border-main px-2 py-1.5">
              <Button variant="ghost" size="sm" onClick={() => setAll(true)}>
                {t("clusterBackups.history.more")}
              </Button>
            </div>
          )}
        </Container>
      )}
      <Unlisted backups={data.unread} />
      {all ? <Older entries={entries} total={data.totalBackups ?? 0} /> : null}
      {opened ? <Details entry={opened} onClose={() => setOpened(undefined)} /> : null}
    </section>
  )
}

/** The backups in the bucket that the list can't hold, as Velero can't read them. */
function Unlisted({ backups }: { backups: Schemas.UnreadBackup[] }) {
  const t = useT()
  const groups = [backups.filter((b) => b.otherKey), backups.filter((b) => !b.otherKey)]
  return groups.map((group) => {
    // Velero's names end in the time.
    const newest = group.toSorted((a, b) => (a.name < b.name ? 1 : -1))[0]
    if (!newest) return null
    return (
      <div key={String(newest.otherKey)} className="flex flex-col gap-1">
        <p className="type-meta text-secondary">
          {newest.otherKey
            ? t("clusterBackups.history.otherKey", group.length, newest.name)
            : t("clusterBackups.history.unread", group.length, newest.name)}
        </p>
        {newest.otherKey ? null : <VeleroSaid said={newest.reason} />}
      </div>
    )
  })
}

const nameOf = (entry: HistoryEntry) =>
  entry.type === "backup" ? entry.backup.name : entry.restore.name
const keyOf = (entry: HistoryEntry) => `${entry.type}/${nameOf(entry)}`

const takenOf = (entries: HistoryEntry[], name: string) =>
  entries.find((e) => e.type === "backup" && e.backup.name === name)?.at

/** That the list holds only the newest backups. */
function Older({ entries, total }: { entries: HistoryEntry[]; total: number }) {
  const t = useT()
  const listed = entries.filter((e) => e.type === "backup").length
  if (total <= listed) return null
  return <p className="type-meta text-secondary">{t("clusterBackups.newest", listed, total)}</p>
}

const restorable = (backup: Backup) =>
  backup.outcome === "succeeded" || backup.outcome === "partiallyFailed"

function toneOf(entry: HistoryEntry): Tone {
  if (entry.type === "backup") return outcomeHealth[entry.backup.outcome]
  return outcomeHealth[entry.restore.outcome]
}

function Entry({
  entry,
  gate,
  onOpen,
  source,
  onRestore,
}: {
  entry: HistoryEntry
  /** When the backup a restore used was taken. */
  source: string | undefined
  gate: Gate
  onOpen: () => void
  onRestore: (backup: string) => void
}) {
  const { t, locale } = useI18n()
  const words = useBackupWords()
  const name = nameOf(entry)
  const title = entry.at ? capitalized(formatDayTime(entry.at, locale)) : name
  const stored = entry.type === "backup" && restorable(entry.backup)
  const from =
    entry.type === "restore" ? (source ? formatDayTime(source, locale) : entry.restore.backup) : ""
  return (
    <ListRow
      tone={toneOf(entry)}
      title={title}
      sub={entry.type === "backup" ? words(entry.backup) : restoreWords(t, entry.restore, from)}
    >
      <EntryMenu
        title={title}
        backup={stored ? name : undefined}
        gate={gate}
        onOpen={onOpen}
        onRestore={onRestore}
      />
    </ListRow>
  )
}

/** A row's details, and for a backup that left its data, its download and a restore from it. */
function EntryMenu({
  title,
  backup,
  gate,
  onOpen,
  onRestore,
}: {
  title: string
  backup: string | undefined
  gate: Gate
  onOpen: () => void
  onRestore: (backup: string) => void
}) {
  const t = useT()
  return (
    <Menu>
      <MenuTrigger
        render={
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={t("clusterBackups.history.menu", title)}
          />
        }
      >
        <DotsThreeIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent>
        <MenuItem onClick={onOpen}>{t("clusterBackups.history.details")}</MenuItem>
        {backup ? (
          <>
            <MenuItem render={<a href={backupDownloadUrl(backup)} download />}>
              {t("clusterBackups.download")}
            </MenuItem>
            {gate.open ? (
              <MenuItem onClick={() => onRestore(backup)}>
                {t("clusterBackups.history.restore")}
              </MenuItem>
            ) : null}
          </>
        ) : null}
      </MenuContent>
    </Menu>
  )
}

/** The facts of one backup or restore, with the original error. */
function Details({ entry, onClose }: { entry: HistoryEntry; onClose: () => void }) {
  const t = useT()
  const object = entry.type === "backup" ? entry.backup.object : entry.restore.object
  const name = nameOf(entry)
  return (
    <FormDrawer onClose={onClose} title={t("clusterBackups.history.details")} footer={undefined}>
      <div className="flex flex-col gap-3">
        <Sheet>
          <Facts>
            <Fact label={t("clusterBackups.table.name")}>
              <span className="min-w-0 truncate type-mono" translate="no">
                <ObjectName link={object}>{name}</ObjectName>
              </span>
            </Fact>
            {entry.type === "backup" ? (
              <BackupFacts backup={entry.backup} />
            ) : (
              <RestoreFacts restore={entry.restore} />
            )}
          </Facts>
        </Sheet>
        <Original entry={entry} />
      </div>
    </FormDrawer>
  )
}

function Words({ label, value }: { label: string; value: string | false | undefined }) {
  if (!value) return null
  return (
    <Fact label={label}>
      <span className="min-w-0 wrap-anywhere">{value}</span>
    </Fact>
  )
}

function useSize(backup: Backup) {
  const t = useT()
  const { memory } = useQuantityFormat()
  if ((backup.bytesErrors?.length ?? 0) > 0) return t("clusterBackups.sizeUnknown")
  return backup.bytes ? memory(backup.bytes) : undefined
}

function useProblems(item: { errors: number; warnings: number }) {
  const t = useT()
  return [
    item.errors > 0 ? t("clusterBackups.errors", item.errors) : "",
    item.warnings > 0 ? t("clusterBackups.warnings", item.warnings) : "",
  ]
    .filter(Boolean)
    .join(t("common.sep"))
}

function BackupFacts({ backup }: { backup: Backup }) {
  const { t, locale } = useI18n()
  const size = useSize(backup)
  const problems = useProblems(backup)
  if (backup.error) return null
  const kept = backup.expiresAt
    ? t("clusterBackups.keptUntil", formatDate(backup.expiresAt, locale))
    : undefined
  return (
    <>
      <Words label={t("clusterBackups.schedule")} value={backup.schedule ?? undefined} />
      <Words
        label={t("clusterBackups.goesTo")}
        value={backup.location ?? t("clusterBackups.locationUnread")}
      />
      <Words
        label={t("clusterBackups.covers")}
        value={scopeWords(t, backup, t("clusterBackups.history.allProjects"))}
      />
      <Words
        label={t("clusterBackups.history.items")}
        value={backup.items != null && t("clusterBackups.items", backup.items, backup.totalItems)}
      />
      <Words label={t("clusterBackups.history.size")} value={size} />
      <Words label={t("clusterBackups.history.problems")} value={problems} />
      <Words
        label={t("clusterBackups.volumes")}
        value={t(backup.fsBackup ? "clusterBackups.fsOn" : "clusterBackups.fsOff")}
      />
      <Words label={t("clusterBackups.keeps")} value={kept} />
    </>
  )
}

function RestoreFacts({ restore }: { restore: Restore }) {
  const t = useT()
  const problems = useProblems(restore)
  return (
    <>
      <Words label={t("clusterBackups.history.source")} value={restore.backup} />
      <Words label={t("clusterBackups.covers")} value={t("common.list", restore.namespaces)} />
      <Words label={t("clusterBackups.history.problems")} value={problems} />
    </>
  )
}

/** The error as Velero or the cluster gave it. */
function Original({ entry }: { entry: HistoryEntry }) {
  const item = entry.type === "backup" ? entry.backup : entry.restore
  const said = item.error ? reasonOf(item.error) : item.reason
  return said ? <VeleroSaid said={said} /> : null
}

function VeleroSaid({ said }: { said: string }) {
  return (
    <p className="type-mono wrap-anywhere text-secondary" translate="no" lang="en">
      {said}
    </p>
  )
}
