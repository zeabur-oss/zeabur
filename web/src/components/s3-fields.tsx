import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useEffect, useRef, type ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { isUnread, shownData, type Schemas } from "@/api/client"
import { s3DestinationsQuery } from "@/api/queries"
import { FormField } from "@/components/form-field"
import { UnreadList } from "@/components/refused"
import { useI18n, useT } from "@/i18n"
import {
  type BackupTime,
  browserOffset,
  clock,
  clockMinute,
  clocksChange,
  shiftTime,
  utcWords,
} from "@/lib/backup-time"
import { listItems, unreadError } from "@/lib/status"
import type { TargetProblem } from "@/model/databases"
import { dayName } from "@/model/image-updates"
import { type Destination, fromDestination, manual, type S3Target } from "@/model/s3-destinations"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Select } from "@zeabur-oss/design-system/components/select"

type S3 = S3Target
type Field = Exclude<keyof S3, "destination">

const MANUAL = "\u0000manual"

/** The cluster's S3 destinations, or typing the fields. A blank form starts on the first
 * destination. Choosing one fills the fields; the plan copies its keys. */
export function DestinationPicker({
  value,
  blank,
  typed,
  onPick,
}: {
  value?: string
  /** What typing the fields is called, when it is not "Enter manually". */
  typed?: string
  /** Nothing is typed yet, so a destination may fill the form. */
  blank: boolean
  onPick: (destination: Destination | undefined) => void
}) {
  const t = useT()
  const query = useQuery(s3DestinationsQuery)
  const found = shownData(query)
  const items = listItems(found?.destinations) ?? []
  const usable = found !== undefined && !found.canUseKeys.denied
  const started = useFirstPick(
    usable && blank && value === undefined ? items[0] : undefined,
    onPick,
  )
  const unread = unreadError(found?.destinations)
  const notice = isUnread(query) ? (
    <p className="type-meta text-secondary">{t("s3d.unread")}</p>
  ) : unread ? (
    <UnreadList error={unread} what={t("s3d.what")} />
  ) : null
  if (items.length === 0 && value === undefined)
    return notice ?? (found?.canChange.allowed ? <NoDestinations /> : null)
  return (
    <>
      {notice}
      <DestinationSelect
        value={value}
        found={found}
        typed={typed}
        onValueChange={(name) => {
          started.current = true
          onPick(items.find((d) => d.name === name))
        }}
      />
    </>
  )
}

/** The choice itself; a person who may not use the destinations' keys sees why it is closed. */
function DestinationSelect({
  value,
  found,
  typed,
  onValueChange,
}: {
  value?: string
  found: Schemas.S3Destinations | undefined
  typed?: string
  onValueChange: (name: string) => void
}) {
  const t = useT()
  const usable = found !== undefined && !found.canUseKeys.denied
  const names = usable ? (listItems(found.destinations) ?? []).map((d) => d.name) : []
  const copied = value === undefined ? undefined : t("s3d.copied", value)
  return (
    <FormField
      label={t("s3d.pick")}
      hint={found?.canUseKeys.denied ? t("s3d.denied", found.namespace) : copied}
    >
      <Select
        size="sm"
        disabled={!usable && value === undefined}
        value={value ?? MANUAL}
        onValueChange={onValueChange}
        items={[
          ...(value && !names.includes(value) ? [{ value, label: value }] : []),
          ...names.map((name) => ({ value: name, label: name })),
          { value: MANUAL, label: typed ?? t("s3d.manual") },
        ]}
      />
    </FormField>
  )
}

/** Picks `first` once. The returned ref is set when the person picks, so no later pick follows. */
function useFirstPick(
  first: Destination | undefined,
  onPick: (destination: Destination | undefined) => void,
) {
  const started = useRef(false)
  useEffect(() => {
    if (!first || started.current) return
    started.current = true
    onPick(first)
  }, [first, onPick])
  return started
}

function NoDestinations() {
  const t = useT()
  return (
    <p className="type-meta text-muted-foreground">
      {t("s3d.none")}
      {t("common.gap")}
      <Link
        to="/cluster/backups"
        hash="s3-destinations"
        className="text-foreground hover:underline"
      >
        {t("s3d.add")}
      </Link>
    </p>
  )
}

interface S3FieldsProps {
  target: S3
  set: (patch: Partial<S3>) => void
  errors: (problem: TargetProblem) => string[]
  /** The folder's placeholder; without it there is no folder field. */
  folder?: string
  folderHint?: string
  /** These replace the key and region fields' own hints. */
  keysHint?: string
  regionHint?: string
  /** The S3 destination the location in use came from, for backups already set up. */
  current?: string
}

/** Where backups go in S3-compatible storage, and its keys. A destination already says the rest, so
 * its details stay closed; without one they are typed. */
export function S3Fields(props: S3FieldsProps) {
  const t = useT()
  const { target, set, folder, current } = props
  const known = target.destination !== undefined || current !== undefined
  return (
    <>
      <DestinationPicker
        value={target.destination}
        blank={!target.endpoint && !target.bucket && !target.accessKey}
        typed={current === undefined ? undefined : t("s3d.current", current)}
        onPick={(d) => set(d ? fromDestination(d, folder) : manual())}
      />
      {known ? (
        <Collapsible>
          <CollapsibleTrigger variant="disclosure">
            <CaretRightIcon aria-hidden="true" />
            {t("s3d.details")}
          </CollapsibleTrigger>
          <CollapsibleContent>
            <div className="flex flex-col gap-4 pt-3">
              <LocationFields {...props} />
            </div>
          </CollapsibleContent>
        </Collapsible>
      ) : (
        <LocationFields {...props} />
      )}
    </>
  )
}

function LocationFields({
  target,
  set,
  errors,
  folder,
  folderHint,
  keysHint,
  regionHint,
}: S3FieldsProps) {
  const t = useT()
  const text = (key: Field, value: string) => (
    <Input
      size="sm"
      mono
      value={target[key]}
      placeholder={value}
      autoComplete="off"
      spellCheck={false}
      onChange={(event) => set({ [key]: event.target.value })}
    />
  )
  return (
    <>
      <FormField label={t("db.backup.endpoint")} errors={errors("endpoint")}>
        {text("endpoint", "https://s3.example.com")}
      </FormField>
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <FormField label={t("db.backup.bucket")} errors={errors("bucket")}>
          {text("bucket", "")}
        </FormField>
        {folder === undefined ? null : (
          <FormField label={t("db.backup.path")} hint={folderHint}>
            {text("path", folder)}
          </FormField>
        )}
        {target.destination === undefined ? (
          <KeyFields target={target} set={set} errors={errors} text={text} hint={keysHint} />
        ) : null}
        <FormField label={t("db.backup.region")} hint={regionHint ?? t("db.backup.regionHint")}>
          {text("region", "")}
        </FormField>
      </div>
    </>
  )
}

function KeyFields({
  target,
  set,
  errors,
  text,
  hint,
}: {
  target: S3
  set: (patch: Partial<S3>) => void
  errors: (problem: TargetProblem) => string[]
  text: (key: Field, value: string) => ReactNode
  hint?: string
}) {
  const t = useT()
  return (
    <>
      <FormField label={t("db.backup.accessKey")} hint={hint} errors={errors("keys")}>
        {text("accessKey", "")}
      </FormField>
      <FormField label={t("db.backup.secretKey")}>
        <Input
          size="sm"
          mono
          type="password"
          value={target.secretKey}
          autoComplete="new-password"
          onChange={(event) => set({ secretKey: event.target.value })}
        />
      </FormField>
    </>
  )
}

/** When backups run, in the browser's time; the form keeps it in UTC. */
export function BackupTimeField({
  value,
  onChange,
}: {
  value: BackupTime
  onChange: (time: BackupTime) => void
}) {
  const { t, locale } = useI18n()
  const offset = browserOffset()
  const local = shiftTime(value, offset)
  const set = (change: Partial<BackupTime>) => onChange(shiftTime({ ...local, ...change }, -offset))
  const zone = Intl.DateTimeFormat().resolvedOptions().timeZone
  return (
    <>
      <FormField label={t("db.backup.frequency")}>
        <Select
          size="sm"
          value={value.weekly ? "weekly" : "daily"}
          onValueChange={(often) => set({ weekly: often === "weekly" })}
          items={[
            { value: "daily", label: t("backupTime.everyDay") },
            { value: "weekly", label: t("backupTime.everyWeek") },
          ]}
        />
      </FormField>
      {value.weekly ? (
        <FormField label={t("imageUpdates.day")}>
          <Select
            size="sm"
            value={String(local.day)}
            onValueChange={(day) => set({ day: Number(day) })}
            items={[0, 1, 2, 3, 4, 5, 6].map((d) => ({
              value: String(d),
              label: dayName(d, locale),
            }))}
          />
        </FormField>
      ) : null}
      <FormField
        label={t("clusterBackups.time")}
        hint={t("backupTime.hint", zone, utcWords(t, value), clocksChange())}
      >
        <Input
          size="sm"
          type="time"
          required
          value={clock(local.minute)}
          onChange={(event) => {
            const minute = clockMinute(event.target.value)
            if (minute !== undefined) set({ minute })
          }}
        />
      </FormField>
    </>
  )
}
