import { useState } from "react"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"
import { Input } from "@zeabur-oss/design-system/components/input"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"
import { Spinner } from "@zeabur-oss/design-system/components/spinner"
import { FormField } from "@/components/form-field"
import { useDeploy } from "@/components/plan/deploy"
import { Problem } from "@/components/problem"
import { useT, type Translate } from "@/i18n"
import { serviceTitle, type Service } from "@/model/service"
import { groupChange, groupSections, validGroup, type GroupSection } from "@/model/service-group"

export function MoveServices({
  project,
  services,
  selected,
  databases,
  rename,
  close,
}: {
  project: string
  services: Service[]
  selected: Service[]
  databases?: string[]
  rename?: string
  close: () => void
}) {
  const t = useT()
  const sections = groupSections(services, {})
  const { choice, choose, typed, type, entering, errors, changes } = useGroupChange(
    selected,
    sections.map((s) => s.name),
    rename,
  )
  const { deploy, deploying, refusal, dialog } = useDeploy(project, close)
  const action = t(rename ? "serviceMenu.rename" : "serviceMenu.move")
  const title = rename ? action : t("serviceMenu.moveTitle", selected.length)
  const ready = !deploying && changes.length > 0 && errors.length === 0
  if (dialog) return dialog
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close()
      }}
    >
      <DialogContent>
        <DialogHeader closeLabel={t("common.close")}>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>{t("serviceMenu.moveHint")}</DialogDescription>
        </DialogHeader>
        <DialogBody>
          <p className="mb-3 type-body wrap-anywhere" translate="no">
            {t("common.list", selected.map(serviceTitle))}
          </p>
          {rename && databases?.length ? (
            <p>{t("serviceMenu.stays", t("common.list", databases), rename)}</p>
          ) : null}
          {rename ? null : (
            <GroupChoices
              label={title}
              sections={sections}
              selected={selected}
              choice={choice}
              choose={choose}
            />
          )}
          {entering ? (
            <FormField label={t("group.name")} errors={errors}>
              <Input
                autoFocus
                value={typed}
                onChange={(e) => type(e.target.value)}
                placeholder={t("group.placeholder")}
              />
            </FormField>
          ) : null}
          {refusal ? <Problem problem={refusal} /> : null}
        </DialogBody>
        <DialogFooter>
          <Button variant="ghost" size="sm" onClick={close}>
            {t("edit.cancel")}
          </Button>
          <Button size="sm" disabled={!ready} onClick={() => void deploy({ title, changes })}>
            {deploying ? <Spinner /> : null}
            {action}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** The group chosen or typed, and what moving `selected` there changes. */
function useGroupChange(selected: Service[], taken: string[], rename?: string) {
  const t = useT()
  const [choice, choose] = useState<string | undefined>()
  const [typed, type] = useState(rename ?? "")
  const entering = !!rename || choice === "*"
  const name = entering ? typed.trim() || undefined : choice
  return {
    choice,
    choose,
    typed,
    type,
    entering,
    errors: entering ? groupErrors(t, name, rename, taken) : [],
    changes: name === rename ? [] : movesTo(selected, name),
  }
}

/** No name yet is no change; an empty one takes the services out of their group. */
const movesTo = (selected: Service[], name?: string) =>
  name === undefined ? [] : selected.flatMap((s) => groupChange(s, name) ?? [])

function GroupChoices({
  label,
  sections,
  selected,
  choice,
  choose,
}: {
  label: string
  sections: GroupSection[]
  selected: Service[]
  choice?: string
  choose: (group: string) => void
}) {
  const t = useT()
  const holdsAll = (group: string) => selected.every((s) => (s.group ?? "") === group)
  return (
    <RadioGroup
      aria-label={label}
      value={choice ?? "?"}
      onValueChange={(value) => choose(String(value))}
    >
      {sections.map(({ name }) => (
        <RadioOption
          key={name}
          value={name}
          label={name || t("project.ungrouped")}
          description={holdsAll(name) ? t("serviceMenu.current") : undefined}
        />
      ))}
      <RadioOption value="*" label={t("group.new")} />
    </RadioGroup>
  )
}

function groupErrors(
  t: Translate,
  name: string | undefined,
  rename: string | undefined,
  taken: string[],
) {
  if (!name) return []
  if (!validGroup(name)) return [t("group.invalid")]
  return name !== rename && taken.includes(name) ? [t("serviceMenu.taken")] : []
}
