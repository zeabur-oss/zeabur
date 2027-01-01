import { useQuery } from "@tanstack/react-query"
import { useId, useState, type ReactNode } from "react"

import { isUnread } from "@/api/client"
import { membersQuery, type MemberChange } from "@/api/members"
import { projectNamesQuery } from "@/api/queries/projects"
import { FilterField } from "@/components/filter-field"
import { useProjectMention } from "@/components/members/member-plan"
import { Problem } from "@/components/problem"
import { Sheet } from "@/components/section"
import { useT } from "@/i18n"
import {
  accessGains,
  accessLosses,
  accessSummary,
  grantableProjects,
  grantsOf,
  memberName,
  pickerHasFilter,
  pickerProjects,
  type Member,
  type ProjectGrant,
  type ProjectRole,
} from "@/model/members"
import { projectTitle } from "@/model/project"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Label } from "@zeabur-oss/design-system/components/label"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

export type Chosen = ReadonlyMap<string, ProjectRole>

/** The access a person chose in a form. */
export interface Wanted {
  admin: boolean
  chosen: Chosen
}

/** A project by its title, with its namespace after it when the two differ. */
export function ProjectLabel({ name, title }: { name: string; title: string }) {
  if (title === name)
    return (
      <span className="truncate font-mono" translate="no" title={name}>
        {name}
      </span>
    )
  return (
    <span className="flex min-w-0 items-baseline gap-2" title={`${title} (${name})`}>
      <span className="truncate" translate="no">
        {title}
      </span>
      <span className="truncate font-mono type-meta text-muted-foreground" translate="no">
        {name}
      </span>
    </span>
  )
}

/** A project's name as the sidebar shows it; its namespace until the projects load. */
export function useProjectTitle(): (project: string) => string {
  const projects = useQuery(projectNamesQuery)
  return (project) =>
    projectTitle(
      projects.data?.items.find((item) => item.name === project),
      project,
    )
}

/** A member's rights in a few words, a line per role: admin, each role with up to three projects
 * named, none, or that Zeabur could not read them. */
export function useAccessLines(): (member: Pick<Member, "role" | "projects">) => string[] {
  const t = useT()
  const projectRoles = useQuery(membersQuery).data?.projectRoles
  const title = useProjectTitle()
  return (member) => {
    const summary = accessSummary(member, title)
    switch (summary.kind) {
      case "admin":
        return [t("members.role.admin")]
      case "unknown":
        return [t(projectRoles ? "roles.unread" : "members.role.member")]
      case "none":
        return [t("roles.none")]
      case "projects":
        return summary.roles.map(({ role, named, count }) =>
          named.length > 0
            ? t("roles.in", t(`roles.${role}`), t("common.list", named))
            : t("roles.inCount", t(`roles.${role}`), count),
        )
    }
  }
}

/** Admin, or a role in each project. Without the member roles, admin or nothing. */
export function AccessFields({
  projectRoles,
  admin,
  onAdmin,
  chosen,
  onChosen,
  held = [],
}: {
  projectRoles: boolean
  admin: boolean
  onAdmin: (admin: boolean) => void
  chosen: Chosen
  onChosen: (chosen: Chosen) => void
  held?: string[]
}) {
  const t = useT()
  const adminId = useId()
  if (!projectRoles)
    return (
      <div className="flex items-start gap-2.5 text-sm">
        <Checkbox
          id={adminId}
          checked={admin}
          onCheckedChange={(checked) => onAdmin(checked)}
          className="mt-0.5"
        />
        <div className="flex flex-col gap-0.5">
          <Label htmlFor={adminId}>{t("invite.admin")}</Label>
          <span className="type-meta text-secondary">{t("members.adminHint")}</span>
        </div>
      </div>
    )
  return (
    <fieldset className="flex min-w-0 flex-col gap-3 text-sm">
      <legend className="mb-3 text-sm font-medium">{t("roles.legend")}</legend>
      <RadioGroup
        value={admin ? "admin" : "projects"}
        onValueChange={(value) => onAdmin(value === "admin")}
      >
        <RadioOption
          value="projects"
          label={t("roles.projects")}
          description={t("roles.projectsHint")}
        />
        <RadioOption value="admin" label={t("invite.admin")} description={t("members.adminHint")} />
      </RadioGroup>
      {admin ? null : (
        <ProjectPicker
          chosen={chosen}
          onChosen={onChosen}
          held={held}
          none={t("roles.noneChosen")}
        />
      )}
    </fieldset>
  )
}

/** The roles a member can be given, as the server lists them. */
export function useRoles() {
  const t = useT()
  const members = useQuery(membersQuery)
  return (members.data?.assignableRoles ?? []).map((value) => ({
    value,
    label: t(`roles.${value}`),
    hint: t(`roles.${value}Hint`),
  }))
}

/** Every project with the role in it, "No access" by default; a filter once there are many. */
export function ProjectPicker({
  chosen,
  onChosen,
  held,
  none,
}: {
  chosen: Chosen
  onChosen: (chosen: Chosen) => void
  held: string[]
  /** What it means to choose no project. */
  none: ReactNode
}) {
  const t = useT()
  const projects = useQuery(projectNamesQuery)
  const roles = useRoles()
  const [query, setQuery] = useState("")
  const [first] = useState(() => new Set(chosen.keys()))
  const [others, setOthers] = useState(false)
  if (projects.isPending) return <Skeleton variant="card" className="h-24" />
  if (isUnread(projects)) return <Problem error={projects.error} />
  const names = grantableProjects(projects.data.items, held, others)
  const title = (name: string) =>
    projectTitle(
      projects.data.items.find((item) => item.name === name),
      name,
    )
  const shown = pickerProjects(names, chosen, query, first, title)
  const pick = (name: string, role: ProjectRole | typeof NO_ACCESS) => {
    const next = new Map(chosen)
    if (role === NO_ACCESS) next.delete(name)
    else next.set(name, role)
    onChosen(next)
  }
  return (
    <div className="flex min-w-0 flex-col gap-3">
      <dl className="flex flex-col gap-1 type-meta">
        {roles.map(({ value, label, hint }) => (
          <div key={value} className="flex gap-3">
            <dt className="shrink-0 font-medium text-main">{label}</dt>
            <dd className="min-w-0 text-secondary">{hint}</dd>
          </div>
        ))}
      </dl>
      {names.length === 0 ? (
        <p className="text-secondary">{t("roles.noProjects")}</p>
      ) : (
        <>
          {pickerHasFilter(names.length) ? (
            <FilterField value={query} onChange={setQuery} label={t("roles.filter")} wide />
          ) : null}
          <ul
            aria-label={t("roles.projects")}
            className="max-h-96 divide-y divide-v2-border overflow-y-auto rounded-xl border border-v2-border bg-card"
          >
            {shown.length === 0 ? (
              <li className="px-4 py-3 text-secondary">{t("roles.noMatch")}</li>
            ) : (
              shown.map((name) => (
                <li key={name} className="flex min-h-11 min-w-0 items-center gap-3 px-4 py-1.5">
                  <span className="flex min-w-0 flex-1">
                    <ProjectLabel name={name} title={title(name)} />
                  </span>
                  <Select
                    size="sm"
                    className="w-28 shrink-0"
                    items={[{ value: NO_ACCESS, label: t("roles.noAccess") }, ...roles]}
                    value={chosen.get(name) ?? NO_ACCESS}
                    onValueChange={(role) => pick(name, role)}
                    aria-label={t("roles.roleIn", title(name))}
                  />
                </li>
              ))
            )}
          </ul>
          {chosen.size === 0 ? <p className="type-meta text-secondary">{none}</p> : null}
        </>
      )}
      <ShowOthers
        hidden={grantableProjects(projects.data.items, held, true).length - names.length}
        onShow={() => setOthers(true)}
      />
    </div>
  )
}

const NO_ACCESS = "none"

function ShowOthers({ hidden, onShow }: { hidden: number; onShow: () => void }) {
  const t = useT()
  if (hidden === 0) return null
  return (
    <Button variant="link" size="xs" className="self-start" onClick={onShow}>
      {t("roles.showOthers", hidden)}
    </Button>
  )
}

/** Roles in projects in a few words: "Developer in shop and Viewer in blog". */
export function useRoleLine(): (grants: readonly ProjectGrant[]) => string {
  const t = useT()
  const title = useProjectMention()
  return (grants) =>
    t(
      "common.list",
      grants.map((g) => t("roles.in", t(`roles.${g.role}`), title(g.project))),
    )
}

/** A change of access in words: what `name` loses, then what they get. */
export function useAccessWords(): (
  name: string,
  held: Pick<Member, "role" | "projects">,
  wanted: Wanted,
) => { losses: string[]; gains: string[]; becomesAdmin: boolean } {
  const t = useT()
  const title = useProjectMention()
  const roleLine = useRoleLine()
  const titles = (names: string[]) => t("common.list", names.map(title))
  return (name, held, { admin, chosen }) => {
    const lost = accessLosses(held, admin, chosen)
    const gained = accessGains(held, admin, chosen)
    return {
      losses: [
        lost.admin ? t("roles.losesAdmin", name) : "",
        lost.removed.length > 0 ? t("roles.losesProjects", name, titles(lost.removed)) : "",
        lost.lowered.length > 0 ? t("roles.losesChanges", name, titles(lost.lowered)) : "",
      ].filter(Boolean),
      gains: [
        gained.added.length > 0 ? t("members.plan.gets", name, roleLine(gained.added)) : "",
        gained.raised.length > 0 ? t("members.plan.raised", name, titles(gained.raised)) : "",
      ].filter(Boolean),
      becomesAdmin: gained.admin,
    }
  }
}

/** A change of a member's access as its plan: what they lose first, then what they get. */
export function useAccessChange(): (
  member: Member,
  wanted: Wanted,
) => {
  change: MemberChange
  consequence?: string
  lines: string[]
  destructive: boolean
} {
  const t = useT()
  const words = useAccessWords()
  return (member, wanted) => {
    const name = memberName(member)
    const { losses, gains, becomesAdmin } = words(name, member, wanted)
    return {
      change: {
        op: "access",
        username: member.username,
        admin: wanted.admin,
        projects: wanted.admin ? [] : grantsOf(wanted.chosen),
      },
      consequence:
        losses.length > 0
          ? t("common.sentences", [...losses, t("roles.openTerminals")])
          : becomesAdmin
            ? t("roles.becomesAdmin", name)
            : undefined,
      lines: gains,
      destructive: losses.length > 0,
    }
  }
}

/** The role in each project, where it cannot be changed. */
export function ProjectRoles({ projects }: { projects: readonly ProjectGrant[] }) {
  const t = useT()
  const title = useProjectTitle()
  return (
    <Sheet>
      <ul className="divide-y divide-v2-border">
        {projects.map(({ project, role }) => (
          <li key={project} className="flex min-h-11 items-center gap-3 px-4 py-1.5">
            <span className="flex min-w-0 flex-1">
              <ProjectLabel name={project} title={title(project)} />
            </span>
            <span className="text-secondary">{t(`roles.${role}`)}</span>
          </li>
        ))}
      </ul>
    </Sheet>
  )
}
