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
import { FormField } from "@/components/form-field"
import type { PlanAsk } from "@/components/plan/planner"
import { useT, type Translate } from "@/i18n"
import { serviceTitle, type Service } from "@/model/service"
import { groupChange, groupSections, validGroup } from "@/model/service-group"

export function MoveServices({
  services,
  selected,
  rename,
  close,
  save,
}: {
  services: Service[]
  selected: Service[]
  rename?: string
  close: () => void
  save: (ask: PlanAsk) => void
}) {
  const t = useT()
  const sections = groupSections(services, {})
  const [choice, choose] = useState<string | undefined>()
  const [typed, type] = useState(rename ?? "")
  const entering = !!rename || choice === "*"
  const name = entering ? typed.trim() : choice
  const errors = groupErrors(
    t,
    entering,
    name,
    rename,
    sections.map((s) => s.name),
  )
  const changes =
    name === undefined || (entering && !name)
      ? []
      : selected.flatMap((s) => groupChange(s, name) ?? [])
  const title = t(rename ? "serviceMenu.rename" : "serviceMenu.move")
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
          {!rename ? (
            <RadioGroup
              aria-label={title}
              value={choice ?? "?"}
              onValueChange={(value) => choose(String(value))}
            >
              {sections.map((section) => (
                <RadioOption
                  key={section.name}
                  value={section.name}
                  label={section.name || t("project.ungrouped")}
                />
              ))}
              <RadioOption value="*" label={t("group.new")} />
            </RadioGroup>
          ) : null}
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
        </DialogBody>
        <DialogFooter>
          <Button variant="ghost" size="sm" onClick={close}>
            {t("edit.cancel")}
          </Button>
          <Button
            size="sm"
            disabled={!changes.length || errors.length > 0}
            onClick={() => save({ title, changes })}
          >
            {t("edit.review")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function groupErrors(
  t: Translate,
  entering: boolean,
  name: string | undefined,
  rename: string | undefined,
  taken: string[],
) {
  if (!entering || !name) return []
  if (!validGroup(name)) return [t("group.invalid")]
  return name !== rename && taken.includes(name) ? [t("serviceMenu.taken")] : []
}
