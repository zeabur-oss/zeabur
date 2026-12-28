import { useState } from "react"

import { FilterField } from "@/components/filter-field"
import { ProjectLabel, useProjectTitle } from "@/components/members/access"
import { useT } from "@/i18n"
import type { AiSettings } from "@/model/ai-builder"
import { pickerHasFilter, pickerProjects } from "@/model/members"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"

/** The projects that can use AI, each with a checkbox, and what a change does to one. */
export function ProjectsField({
  settings,
  chosen,
  onChosen,
}: {
  settings: AiSettings
  chosen: readonly string[]
  onChosen: (chosen: string[]) => void
}) {
  const t = useT()
  const title = useProjectTitle()
  const [query, setQuery] = useState("")
  const [first] = useState(() => new Set(chosen))
  const states = new Map(settings.projects.map((p) => [p.project, p.state]))
  const names = [...states.keys()].toSorted()
  const checked = new Set(chosen)
  const many = pickerHasFilter(names.length)
  const shown = pickerProjects(names, checked, query, first, title)
  const toggle = (name: string, on: boolean) =>
    onChosen(on ? [...chosen, name] : chosen.filter((other) => other !== name))
  const change = (name: string) => {
    const on = states.get(name) === "on"
    if (on === checked.has(name)) return undefined
    return t(on ? "aiBuilder.dropped" : "aiBuilder.added")
  }
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <div className="flex flex-wrap items-baseline justify-between gap-x-3">
        <span className="type-body font-medium text-main">{t("aiBuilder.projects")}</span>
        {many ? (
          <span className="type-meta text-secondary">
            {t("aiBuilder.projectCount", names.length, checked.size)}
          </span>
        ) : null}
      </div>
      {many ? (
        <FilterField value={query} onChange={setQuery} label={t("roles.filter")} wide />
      ) : null}
      {names.length === 0 ? (
        <p className="type-body text-secondary">{t("roles.noProjects")}</p>
      ) : (
        <Card
          variant="list"
          role="group"
          aria-label={t("aiBuilder.projects")}
          className="max-h-96 overflow-y-auto"
        >
          {shown.length === 0 ? (
            <p className="px-4 py-3 type-body text-secondary">{t("roles.noMatch")}</p>
          ) : (
            shown.map((name) => (
              // oxlint-disable-next-line jsx-a11y/label-has-associated-control
              <label key={name} className="flex min-w-0 items-center gap-3 px-4 py-3 type-body">
                <Checkbox checked={checked.has(name)} onCheckedChange={(on) => toggle(name, on)} />
                <span className="flex min-w-0 flex-1 flex-wrap items-baseline justify-between gap-x-3">
                  <ProjectLabel name={name} title={title(name)} />
                  <span className="type-meta text-secondary">{change(name)}</span>
                </span>
              </label>
            ))
          )}
        </Card>
      )}
      <p className="type-body text-secondary">{t("aiBuilder.projectsHint")}</p>
    </div>
  )
}
