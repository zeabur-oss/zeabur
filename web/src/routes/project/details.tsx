import { IconBox } from "@zeabur-oss/design-system/components/icon-box"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { FormField } from "@/components/form-field"
import { useDeploy } from "@/components/plan/deploy"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"
import { projectGlyphs } from "@/components/project-icon"
import { useT } from "@/i18n"
import { projectIcons, type ProjectIconName } from "@/model/project"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card, CardRow } from "@zeabur-oss/design-system/components/card"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"
import { ToggleGroup, ToggleGroupItem } from "@zeabur-oss/design-system/components/toggle-group"

const NAME_MAX = rules["Change.details.displayName"].maxLength
const DESCRIPTION_MAX = rules["Change.details.description"].maxLength

/** The project's icon, name and description, and the drawer that edits the three. */
export function ProjectDetails({
  namespace,
  readOnly,
}: {
  namespace: Schemas.ProjectNamespace
  readOnly: boolean
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const Icon = projectGlyphs[namespace.icon ?? "folder"]
  return (
    <Card>
      <CardRow
        label={
          <div className="flex items-center gap-3">
            <IconBox>
              <Icon />
            </IconBox>
            <span className="flex min-w-0 flex-col gap-0.5">
              <span>{namespace.displayName || namespace.name}</span>
              <span className="font-normal text-secondary">
                {namespace.description || t("projectSettings.noDescription")}
              </span>
            </span>
          </div>
        }
      >
        {readOnly ? null : (
          <Button variant="secondary" onClick={() => setOpen(true)}>
            {t("projectSettings.edit")}
          </Button>
        )}
      </CardRow>
      {open ? <DetailsDrawer namespace={namespace} onClose={() => setOpen(false)} /> : null}
    </Card>
  )
}

function DetailsDrawer({
  namespace,
  onClose,
}: {
  namespace: Schemas.ProjectNamespace
  onClose: () => void
}) {
  const t = useT()
  const [name, setName] = useState(namespace.displayName ?? "")
  const [description, setDescription] = useState(namespace.description ?? "")
  const [icon, setIcon] = useState<ProjectIconName>(namespace.icon ?? "folder")
  const { deploy, deploying, refusal, dialog } = useDeploy(namespace.name, onClose)
  const tooLong = (value: string, max: number) =>
    [...value.trim()].length > max ? [t("projectSettings.tooLong", max)] : []
  const errors = {
    name: tooLong(name, NAME_MAX),
    description: tooLong(description, DESCRIPTION_MAX),
  }
  const ready = !deploying && errors.name.length + errors.description.length === 0
  const save = () => {
    if (!ready) return
    if (isSaved(namespace, name.trim(), description.trim(), icon)) return onClose()
    void deploy({
      title: t("title.details", namespace.name),
      changes: [
        {
          op: "details",
          displayName: name.trim() || undefined,
          description: description.trim() || undefined,
          // The folder is what a project without an icon shows.
          icon: icon === "folder" && !namespace.icon ? undefined : icon,
        },
      ],
    })
  }
  return (
    <FormDrawer
      title={t("projectSettings.details")}
      onClose={onClose}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={save}
          disabled={!ready}
          label={t("projectSettings.save")}
        />
      }
    >
      <ReviewForm onReview={save}>
        <FormField
          label={t("projectSettings.name")}
          hint={t("projectSettings.nameHint", namespace.name)}
          errors={errors.name}
        >
          <Input
            value={name}
            placeholder={namespace.name}
            onChange={(event) => setName(event.target.value)}
          />
        </FormField>
        <FormField
          label={t("notify.optional", t("projectSettings.description"))}
          errors={errors.description}
        >
          <Textarea
            value={description}
            rows={3}
            placeholder={t("projectSettings.descriptionExample")}
            onChange={(event) => setDescription(event.target.value)}
          />
        </FormField>
        <fieldset>
          <legend className="mb-2 type-body font-medium text-main">
            {t("projectSettings.icon")}
          </legend>
          <ToggleGroup
            aria-label={t("projectSettings.icon")}
            value={[icon]}
            onValueChange={(next) => setIcon(projectIcons.find((id) => id === next[0]) ?? icon)}
          >
            {projectIcons.map((id) => {
              const Glyph = projectGlyphs[id]
              return (
                <ToggleGroupItem
                  key={id}
                  value={id}
                  aria-label={t(`icon.${id}`)}
                  title={t(`icon.${id}`)}
                >
                  <Glyph aria-hidden="true" />
                </ToggleGroupItem>
              )
            })}
          </ToggleGroup>
        </fieldset>
        {refusal ? <Problem problem={refusal} /> : null}
      </ReviewForm>
      {dialog}
    </FormDrawer>
  )
}

const isSaved = (
  saved: Schemas.ProjectNamespace,
  name: string,
  description: string,
  icon: ProjectIconName,
) =>
  name === (saved.displayName ?? "") &&
  description === (saved.description ?? "") &&
  icon === (saved.icon ?? "folder")
