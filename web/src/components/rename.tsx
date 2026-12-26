// The name Zeabur shows for a service, a database or an object store: a menu item that edits it in
// the page's bar, and a row in the settings.
import { useRef, useState } from "react"
import CheckIcon from "~icons/ph/check"
import PencilSimpleIcon from "~icons/ph/pencil-simple"
import XIcon from "~icons/ph/x"

import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { useGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { SettingRow } from "@/components/setting-rows"
import { useT } from "@/i18n"
import { renamed } from "@/model/rename"
import { Alert, AlertDescription, AlertTitle } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"
import { MenuItem } from "@zeabur-oss/design-system/components/menu"

const MAX = rules["Change.setServiceDisplayName.displayName"].maxLength

export interface Renaming {
  /** The object's own name. */
  name: string
  displayName?: string | null
  /** The name shown without a display name. */
  fallback: string
  /** The tool that manages the object, which would undo a new name. */
  tool?: Schemas.Tool | null
  action: "changeServices" | "changeDatabases" | "changeObjectStorage"
  change: (displayName: string | undefined) => Schemas.Change
}

const useEditable = (project: string, { tool, action }: Renaming) =>
  useGate(project, action).open && !tool

/** Reviews the new name at once: it takes effect without a restart, so it waits for no other edit. */
function useRename(project: string, renaming: Renaming, onApplied?: () => void) {
  const t = useT()
  const planner = usePlanner(project, onApplied, true)
  return {
    dialog: planner.dialog,
    /** False when the name stays as it is. */
    review: (typed: string) => {
      const to = renamed(typed, renaming)
      if (to === (renaming.displayName ?? undefined)) return false
      planner.plan({ title: t("title.rename", renaming.name), changes: [renaming.change(to)] })
      return true
    },
  }
}

/** A page's name while it can be edited in place: the menu starts it, the title shows it. */
export function useNameEdit(project: string, renaming: Renaming) {
  const editable = useEditable(project, renaming)
  const [editing, setEditing] = useState(false)
  const started = useRef(false)
  return {
    project,
    renaming,
    editing,
    /** Absent when the person may not rename it. */
    start: editable
      ? () => {
          started.current = true
          setEditing(true)
        }
      : undefined,
    close: () => setEditing(false),
    /** For the menu: the field keeps the keyboard when the menu closes. */
    finalFocus: () => {
      const taken = started.current
      started.current = false
      return !taken
    },
  }
}

export type NameEdit = ReturnType<typeof useNameEdit>

export function RenameItem({ edit }: { edit: NameEdit }) {
  const t = useT()
  if (!edit.start) return null
  return (
    <MenuItem onClick={edit.start}>
      <PencilSimpleIcon aria-hidden="true" />
      {t("files.rename")}
    </MenuItem>
  )
}

/** The page's title. */
export function PageName({ renaming }: { renaming: Renaming }) {
  const title = renaming.displayName ?? renaming.fallback
  return (
    <h1 className="min-w-0 truncate type-name" title={title} translate="no">
      {title}
    </h1>
  )
}

/** The field that takes the place of the name and of the line under it. */
export function NameForm({ edit }: { edit: NameEdit }) {
  const { project, renaming, close: onClose } = edit
  const t = useT()
  const [value, setValue] = useState(renaming.displayName ?? renaming.fallback)
  const rename = useRename(project, renaming, onClose)
  return (
    <>
      <form
        className="flex min-w-0 flex-1 flex-col"
        onSubmit={(event) => {
          event.preventDefault()
          if (!rename.review(value)) onClose()
        }}
        onKeyDown={(event) => {
          if (event.key === "Escape" && !event.nativeEvent.isComposing) onClose()
        }}
      >
        <div className="flex min-w-0 items-center gap-1">
          <Input
            // oxlint-disable-next-line jsx-a11y/no-autofocus -- Rename was chosen to type here
            autoFocus
            size="sm"
            className="w-full max-w-56 min-w-0"
            aria-label={t("part.display-name")}
            aria-describedby="rename-hint"
            autoComplete="off"
            enterKeyHint="done"
            value={value}
            placeholder={renaming.fallback}
            maxLength={MAX}
            onFocus={(event) => event.target.select()}
            onChange={(event) => setValue(event.target.value)}
          />
          <Button type="submit" variant="ghost" size="icon-sm" aria-label={t("edit.review")}>
            <CheckIcon aria-hidden="true" />
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label={t("edit.cancel")}
            onClick={onClose}
          >
            <XIcon aria-hidden="true" />
          </Button>
        </div>
        <p
          id="rename-hint"
          className="truncate type-meta text-secondary"
          title={t("form.nameHint")}
        >
          {t("form.nameHint")}
        </p>
      </form>
      {rename.dialog}
    </>
  )
}

/** The settings row of the name. */
export function NameRow({
  renaming,
  value,
  onChange,
}: {
  renaming: Pick<Renaming, "displayName" | "fallback">
  value: string
  onChange: (value: string) => void
}) {
  const t = useT()
  return (
    <SettingRow
      label={t("part.display-name")}
      hint={t("form.nameHint")}
      value={renaming.displayName ?? renaming.fallback}
    >
      <Input
        size="sm"
        aria-label={t("part.display-name")}
        className="w-full sm:w-56"
        value={value}
        placeholder={renaming.fallback}
        maxLength={MAX}
        onChange={(event) => onChange(event.target.value)}
      />
    </SettingRow>
  )
}

/** Where to change the settings of what another tool manages. */
export function ManagedNote({ tool }: { tool?: Schemas.Tool | null }) {
  const t = useT()
  if (!tool) return null
  return (
    <Alert variant="info">
      <AlertTitle>{t("ops.managedEdit", tool)}</AlertTitle>
      <AlertDescription>{t("common.managedByDetail", tool)}</AlertDescription>
    </Alert>
  )
}
