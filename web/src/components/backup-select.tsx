// The backups to choose from. When some are in an earlier place, each place has its heading, which
// the design system's Select doesn't have.
import { useId, type ReactNode } from "react"
import CaretDownIcon from "~icons/ph/caret-down"
import CheckIcon from "~icons/ph/check"

import { FormField } from "@/components/form-field"
import { useI18n, useT } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import type { Moment, MomentPlace } from "@/model/restore-form"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import { Select } from "@zeabur-oss/design-system/components/select"

interface BackupSelectProps {
  label: string
  moments: Moment[]
  /** Where backups go now. */
  place?: string
  /** What can't be restored yet, by place. */
  earlier: MomentPlace[]
  value: string
  onValue: (id: string) => void
}

function useWords() {
  const { locale } = useI18n()
  return (m: Moment) => (m.at ? formatDayTime(m.at, locale) : m.id)
}

export function BackupSelect(props: BackupSelectProps) {
  const { label, moments, earlier, value, onValue } = props
  const wordsOf = useWords()
  if (earlier.length > 0 || moments.some((m) => m.place)) return <PlacedBackups {...props} />
  return (
    <FormField label={label}>
      <Select
        size="sm"
        className="w-full"
        value={value}
        onValueChange={onValue}
        items={moments.map((m) => ({ value: m.id, label: wordsOf(m) }))}
      />
    </FormField>
  )
}

function PlacedBackups({ label, moments, place, earlier, value, onValue }: BackupSelectProps) {
  const t = useT()
  const id = useId()
  const wordsOf = useWords()
  const chosen = moments.find((m) => m.id === value)
  const before = [...new Set(moments.flatMap((m) => m.place ?? []))]
  const places = moments.every((m) => m.place) ? before : [undefined, ...before]
  return (
    <div className="flex flex-col gap-2">
      <span id={`${id}-label`} className="type-body font-medium text-main">
        {label}
      </span>
      <Menu>
        <MenuTrigger
          id={id}
          aria-labelledby={`${id}-label ${id}`}
          render={<Button variant="secondary" size="sm" className="w-full justify-between" />}
        >
          <span className="min-w-0 truncate">{chosen && wordsOf(chosen)}</span>
          <CaretDownIcon className="size-3.5 shrink-0 text-secondary" aria-hidden="true" />
        </MenuTrigger>
        <MenuContent
          align="start"
          className="max-h-(--available-height) w-(--anchor-width) overflow-y-auto"
        >
          {places.map((at) => (
            <PlaceGroup
              key={at ?? ""}
              label={t(at ? "restore.placeBefore" : "restore.placeNow")}
              place={at ?? place}
            >
              {moments
                .filter((m) => m.place === at)
                .map((m) => (
                  <MenuItem
                    key={m.id}
                    aria-current={m.id === value ? "true" : undefined}
                    onClick={() => onValue(m.id)}
                  >
                    <span className="min-w-0 flex-1 truncate text-main">{wordsOf(m)}</span>
                    {m.id === value ? <CheckIcon aria-hidden="true" /> : null}
                  </MenuItem>
                ))}
            </PlaceGroup>
          ))}
          {earlier.map((group) => (
            <PlaceGroup
              key={group.place}
              label={t("restore.placeBefore")}
              place={group.place}
              note={t("restore.notYet")}
            >
              {group.moments.map((m) => (
                <MenuItem key={m.id} disabled>
                  {wordsOf(m)}
                </MenuItem>
              ))}
            </PlaceGroup>
          ))}
        </MenuContent>
      </Menu>
    </div>
  )
}

interface PlaceGroupProps {
  label: string
  place?: string
  note?: string
  children: ReactNode
}

function PlaceGroup({ label, place, note, children }: PlaceGroupProps) {
  const t = useT()
  const id = useId()
  return (
    <div role="group" aria-labelledby={id}>
      <div id={id} className="px-2.5 pt-2 pb-1 type-meta wrap-anywhere text-secondary">
        {label}
        {place ? (
          <>
            {" "}
            <span className="type-mono" translate="no">
              {place}
            </span>
          </>
        ) : null}
        {note ? `${t("common.sep")}${note}` : null}
      </div>
      {children}
    </div>
  )
}
