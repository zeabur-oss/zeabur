import type { ClipboardEvent } from "react"

import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import { pastedLines, type EnvRow } from "@/model/env-edit"
import { useVariables } from "@/routes/service/variable-context"
import { sourceWords } from "@/routes/service/variable-sources"

import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Select } from "@zeabur-oss/design-system/components/select"
import { listRowVariants } from "@zeabur-oss/design-system/variants/list-row"

/** A row being typed: its name and value. */
export function VariableForm({ row }: { row: EnvRow }) {
  const t = useT()
  const { service, editor, multi } = useVariables()
  const problem = editor.problems.get(row.id)
  const hintId = `${row.id}-hint`
  const paste = (event: ClipboardEvent<HTMLInputElement>) => {
    const lines = pastedLines(event.clipboardData.getData("text"))
    if (!lines) return
    event.preventDefault()
    editor.paste(row, lines)
  }
  return (
    <li>
      <form
        className={cn(
          listRowVariants(),
          "grid grid-cols-variable-phone items-start sm:grid-cols-variable",
        )}
        onSubmit={(event) => {
          event.preventDefault()
          editor.close()
        }}
      >
        <span className="flex min-w-0 flex-col gap-1 max-sm:col-span-2">
          {multi && !row.was ? (
            <Select
              value={row.container}
              onValueChange={(container) => editor.update({ ...row, container })}
              aria-label={t("vars.container")}
              items={service.containers.map(({ name }) => ({ value: name, label: name }))}
            />
          ) : null}
          <Input
            mono
            placeholder={t("vars.namePlaceholder")}
            aria-label={t("vars.name")}
            aria-invalid={problem !== undefined}
            aria-describedby={problem || !row.was ? hintId : undefined}
            value={row.name}
            // oxlint-disable-next-line jsx-a11y/no-autofocus -- the row was opened on request, to be typed in
            autoFocus={!row.was}
            onChange={(event) => editor.update({ ...row, name: event.target.value })}
            onPaste={paste}
          />
          {problem ? (
            <span id={hintId} className="text-xs text-fail-strong">
              {t(`vars.problem.${problem}`)}
            </span>
          ) : row.was ? null : (
            <span id={hintId} className="text-xs text-tertiary">
              {t("vars.pasteHint")}
            </span>
          )}
        </span>
        <span className="flex min-w-0 flex-col gap-1">
          <Input
            mono
            placeholder={t("vars.value")}
            aria-label={t("vars.valueOf", row.was?.name || row.name || t("vars.name"))}
            value={row.value}
            // oxlint-disable-next-line jsx-a11y/no-autofocus -- the row was opened on request, to be typed in
            autoFocus={row.was !== undefined}
            onChange={(event) => editor.update({ ...row, value: event.target.value })}
          />
          {row.from ? (
            <span className="truncate text-xs text-secondary">{sourceWords(t, row.from)}</span>
          ) : null}
        </span>
        <Button type="submit" variant="secondary">
          {t("vars.done")}
        </Button>
      </form>
    </li>
  )
}
