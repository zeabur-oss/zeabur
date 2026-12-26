// The backups to choose from. When some are in an earlier place, each place has its heading.
import { Select } from "@base-ui/react/select"
import CaretDownIcon from "~icons/ph/caret-down"
import CheckIcon from "~icons/ph/check"

import { useI18n } from "@/i18n"
import { cn } from "@/lib/utils"
import { formatDayTime } from "@/lib/format"
import type { Moment, MomentPlace } from "@/model/restore-form"
import { selectTriggerVariants } from "@zeabur-oss/design-system/variants/select"

export function BackupSelect({
  moments,
  place,
  earlier,
  value,
  onValue,
}: {
  moments: Moment[]
  /** Where `moments` are. */
  place?: string
  /** What can't be restored yet, by place. */
  earlier: MomentPlace[]
  value: string
  onValue: (id: string) => void
}) {
  const { t, locale } = useI18n()
  const wordsOf = (m: Moment) => (m.at ? formatDayTime(m.at, locale) : m.id)
  const items = moments.map((m) => ({ value: m.id, label: wordsOf(m) }))
  return (
    <Select.Root items={items} value={value} onValueChange={(id) => id && onValue(id)}>
      <Select.Trigger className={cn(selectTriggerVariants({ size: "sm" }), "w-full")}>
        <Select.Value className="min-w-0 truncate" />
        <Select.Icon className="flex shrink-0 text-secondary">
          <CaretDownIcon className="size-3.5" aria-hidden="true" />
        </Select.Icon>
      </Select.Trigger>
      <Select.Portal>
        <Select.Positioner
          className="isolate z-popup outline-none"
          sideOffset={6}
          collisionPadding={8}
          alignItemWithTrigger={false}
        >
          <Select.Popup className="max-h-(--available-height) w-(--anchor-width) overflow-y-auto rounded-lg border border-v2-border bg-popover p-1 text-sm text-popover-foreground shadow-md outline-none popup-motion">
            <Select.List className="flex flex-col gap-1.5">
              <Select.Group className="flex flex-col gap-0.5">
                {place && earlier.length > 0 ? (
                  <PlaceLabel label={t("restore.placeNow")} place={place} />
                ) : null}
                {moments.map((m) => (
                  <Option key={m.id} id={m.id} words={wordsOf(m)} />
                ))}
              </Select.Group>
              {earlier.map((group) => (
                <Select.Group key={group.place} className="flex flex-col gap-0.5">
                  <PlaceLabel
                    label={t("restore.placeBefore")}
                    place={group.place}
                    note={t("restore.notYet")}
                  />
                  {group.moments.map((m) => (
                    <Option key={m.id} id={m.id} words={wordsOf(m)} disabled />
                  ))}
                </Select.Group>
              ))}
            </Select.List>
          </Select.Popup>
        </Select.Positioner>
      </Select.Portal>
    </Select.Root>
  )
}

function PlaceLabel({ label, place, note }: { label: string; place: string; note?: string }) {
  const { t } = useI18n()
  return (
    <Select.GroupLabel className="px-2 pt-1.5 pb-1 type-meta wrap-anywhere text-secondary">
      {label}{" "}
      <span className="type-mono" translate="no">
        {place}
      </span>
      {note ? `${t("common.sep")}${note}` : null}
    </Select.GroupLabel>
  )
}

function Option({ id, words, disabled }: { id: string; words: string; disabled?: boolean }) {
  return (
    <Select.Item
      value={id}
      disabled={disabled}
      className="flex cursor-pointer items-center gap-2.5 rounded px-2 py-1.5 outline-none select-none data-disabled:pointer-events-none data-disabled:opacity-50 data-highlighted:bg-glass-hover data-selected:bg-glass-selected"
    >
      <Select.ItemText className="min-w-0 flex-1 truncate">{words}</Select.ItemText>
      <Select.ItemIndicator className="flex shrink-0 pl-3 text-main">
        <CheckIcon className="size-4" aria-hidden="true" />
      </Select.ItemIndicator>
    </Select.Item>
  )
}
