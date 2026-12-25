// The name Zeabur shows for a service, a database or an object store: a pencil beside it in the
// page's header, and a row in the settings.
import { useState, type ReactNode } from "react"
import CheckIcon from "~icons/ph/check"
import PencilSimpleIcon from "~icons/ph/pencil-simple"
import XIcon from "~icons/ph/x"

import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { useGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { useEdit } from "@/components/plan/use-edit"
import { ReadOnlySettings, SettingRow, SettingRows, SettingsGroup } from "@/components/setting-rows"
import { useT } from "@/i18n"
import { renamed } from "@/model/rename"
import { Alert, AlertDescription, AlertTitle } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"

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

/** The page's title, with a pencil for a person who may change it. */
export function PageName({ project, renaming }: { project: string; renaming: Renaming }) {
  const t = useT()
  const editable = useEditable(project, renaming)
  const [editing, setEditing] = useState(false)
  const title = renaming.displayName ?? renaming.fallback
  if (editing)
    return <NameForm project={project} renaming={renaming} onClose={() => setEditing(false)} />
  return (
    <div className="flex min-w-0 items-center gap-1">
      <h1 className="min-w-0 truncate type-name" title={title} translate="no">
        {title}
      </h1>
      {editable ? (
        <Button
          variant="ghost"
          size="icon-xs"
          aria-label={t("title.rename", title)}
          onClick={() => setEditing(true)}
        >
          <PencilSimpleIcon aria-hidden="true" />
        </Button>
      ) : null}
    </div>
  )
}

function NameForm({
  project,
  renaming,
  onClose,
}: {
  project: string
  renaming: Renaming
  onClose: () => void
}) {
  const t = useT()
  const [value, setValue] = useState(renaming.displayName ?? renaming.fallback)
  const rename = useRename(project, renaming, onClose)
  return (
    <>
      <form
        className="contents"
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
            // oxlint-disable-next-line jsx-a11y/no-autofocus -- the pencil was pressed to type here
            autoFocus
            size="sm"
            className="w-48 sm:w-56"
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
        <p id="rename-hint" className="order-last w-full type-meta text-secondary">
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
  action,
}: {
  renaming: Pick<Renaming, "displayName" | "fallback">
  value: string
  onChange: (value: string) => void
  /** Beside the field, where no bar holds the edit. */
  action?: ReactNode
}) {
  const t = useT()
  return (
    <SettingRow
      label={t("part.display-name")}
      hint={t("form.nameHint")}
      value={renaming.displayName ?? renaming.fallback}
    >
      <div className="flex items-center gap-2">
        <Input
          size="sm"
          aria-label={t("part.display-name")}
          className="w-full sm:w-56"
          value={value}
          placeholder={renaming.fallback}
          maxLength={MAX}
          onChange={(event) => onChange(event.target.value)}
        />
        {action}
      </div>
    </SettingRow>
  )
}

/** The name of a database or an object store in its settings, with a review of its own. */
export function NameGroup({ project, renaming }: { project: string; renaming: Renaming }) {
  const t = useT()
  const { value, set, reset } = useEdit(renaming.displayName ?? "")
  const editable = useEditable(project, renaming)
  const rename = useRename(project, renaming, reset)
  return (
    <ReadOnlySettings value={!editable}>
      <SettingsGroup title={t("settings.group.name")}>
        <SettingRows id="display-name">
          <form
            onSubmit={(event) => {
              event.preventDefault()
              rename.review(value)
            }}
          >
            <NameRow
              renaming={renaming}
              value={value}
              onChange={set}
              action={
                <Button
                  type="submit"
                  size="sm"
                  disabled={renamed(value, renaming) === (renaming.displayName ?? undefined)}
                >
                  {t("edit.review")}
                </Button>
              }
            />
          </form>
        </SettingRows>
      </SettingsGroup>
      {rename.dialog}
    </ReadOnlySettings>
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
