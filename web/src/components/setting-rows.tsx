// What the Settings tab is built from: a title, a sheet of rows under it, and the drawer that a row
// with several fields opens.
import { createContext, useContext, useState, type ReactNode } from "react"

import { GateNote, useGate, type Action } from "@/components/gate"
import { useAnchor } from "@/components/part-nav"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { useT } from "@/i18n"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card, CardRow } from "@zeabur-oss/design-system/components/card"
import { Switch } from "@zeabur-oss/design-system/components/switch"

/** Whether the settings show as text: another tool manages them, or the person may not change them. */
const ReadOnly = createContext(false)
export const ReadOnlySettings = ReadOnly.Provider
export const useReadOnly = () => useContext(ReadOnly)

export function SettingsGroup({
  title,
  action,
  children,
}: {
  title: string
  action?: ReactNode
  children: ReactNode
}) {
  return (
    <section aria-label={title} className="flex flex-col gap-3">
      <div className="flex h-5 items-center justify-between gap-3">
        <h2 className="type-body font-medium text-main">{title}</h2>
        {action}
      </div>
      <Card variant="list">{children}</Card>
    </section>
  )
}

/** The rows of one setting, with the anchor its links scroll to. */
export function SettingRows({ id, children }: { id: string; children: ReactNode }) {
  const ref = useAnchor<HTMLDivElement>(id)
  return (
    <div ref={ref} id={id} className="scroll-mt-6 divide-y divide-v2-border empty:hidden">
      {children}
    </div>
  )
}

/** One setting: its name, a line of explanation, and its control, or its value as text. */
export function SettingRow({
  label,
  container,
  hint,
  error,
  value,
  children,
}: {
  label: ReactNode
  /** The container it belongs to, when the service has several. */
  container?: string
  hint?: ReactNode
  error?: ReactNode
  /** What a person who cannot change it reads in place of the control. */
  value?: ReactNode
  children?: ReactNode
}) {
  const readOnly = useReadOnly()
  const description = error ? (
    <span role="alert" className="text-fail-strong">
      {error}
    </span>
  ) : (
    hint
  )
  return (
    <CardRow
      className="*:last:empty:hidden max-sm:*:last:w-full"
      label={
        container ? (
          <>
            {label}{" "}
            <span className="type-mono font-normal text-secondary" translate="no">
              {container}
            </span>
          </>
        ) : (
          label
        )
      }
      description={description || undefined}
    >
      {readOnly ? (
        value === undefined ? null : (
          <span className="type-body wrap-anywhere text-main">{value}</span>
        )
      ) : (
        children
      )}
    </CardRow>
  )
}

/** A setting that is on or off. */
export function SettingSwitch({
  label,
  container,
  hint,
  checked,
  onChange,
}: {
  label: string
  container?: string
  hint?: ReactNode
  checked: boolean
  onChange: (checked: boolean) => void
}) {
  const t = useT()
  return (
    <SettingRow
      label={label}
      container={container}
      hint={hint}
      value={t(checked ? "common.on" : "common.off")}
    >
      <Switch
        aria-label={container ? `${label} ${container}` : label}
        checked={checked}
        onCheckedChange={onChange}
      />
    </SettingRow>
  )
}

/** Settings that a permission of their own opens. Where only that one is refused, a line says so. */
export function GatedSettings({
  project,
  action,
  children,
}: {
  project: string
  action: Action
  children: ReactNode
}) {
  const gate = useGate(project, action)
  const readOnly = useReadOnly()
  return (
    <ReadOnlySettings value={readOnly || !gate.open}>
      {readOnly || gate.open ? null : (
        <div className="px-5 py-3">
          <GateNote gate={gate} />
        </div>
      )}
      {children}
    </ReadOnlySettings>
  )
}

/** The button of a row whose fields are in a drawer. */
export function SettingButton({
  children,
  label,
  onClick,
}: {
  children: ReactNode
  /** Names the setting to a screen reader, where several rows have the same button. */
  label?: string
  onClick: () => void
}) {
  return (
    <Button variant="outline" size="sm" aria-label={label} onClick={onClick}>
      {children}
    </Button>
  )
}

/** The way to the settings as Kubernetes keeps them. */
export function YamlRow({ onOpen }: { onOpen: () => void }) {
  const t = useT()
  return (
    <ReadOnlySettings value={false}>
      <SettingRow label="YAML" hint={t("yaml.rowHint")}>
        <SettingButton onClick={onOpen}>{t("yaml.open")}</SettingButton>
      </SettingRow>
    </ReadOnlySettings>
  )
}

/** The fields of one setting. The bar holds them once they are added; closing leaves it as it was. */
export function SettingDrawer<T>({
  title,
  description,
  initial,
  invalid,
  fixed = false,
  saveLabel,
  onSave,
  onClose,
  children,
}: {
  title: ReactNode
  description?: ReactNode
  initial: T
  invalid: (value: T) => boolean
  /** Nothing here can change: the footer only closes the drawer. */
  fixed?: boolean
  /** The footer button, when the value does not wait in a draft. */
  saveLabel?: string
  onSave: (value: T) => void
  onClose: () => void
  /** `tried` once the person asked to add fields that have a problem. */
  children: (value: T, set: (patch: Partial<T>) => void, tried: boolean) => ReactNode
}) {
  const t = useT()
  const [value, setValue] = useState(initial)
  const [tried, setTried] = useState(false)
  const save = () => {
    if (invalid(value)) return setTried(true)
    onSave(value)
    onClose()
  }
  return (
    <FormDrawer
      title={title}
      description={description}
      onClose={onClose}
      footer={
        fixed ? (
          <Button variant="outline" size="sm" className="ml-auto" onClick={onClose}>
            {t("common.close")}
          </Button>
        ) : (
          <ReviewFooter onCancel={onClose} onReview={save} label={saveLabel ?? t("draft.add")} />
        )
      }
    >
      <ReviewForm onReview={save}>
        {children(value, (patch) => setValue((v) => ({ ...v, ...patch })), tried)}
      </ReviewForm>
    </FormDrawer>
  )
}
