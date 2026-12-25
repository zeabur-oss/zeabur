import { useState } from "react"

import type { Schemas } from "@/api/client"
import type { SetupLink } from "@/api/members"
import { FormField, TrimmedInput } from "@/components/form-field"
import { AccessFields, useRoleLine, type Chosen } from "@/components/members/access"
import { StepDrawer } from "@/components/members/frame"
import { useLinkShown } from "@/components/members/link"
import { useMemberPlan } from "@/components/members/member-plan"
import { ReviewFooter } from "@/components/plan/plan-drawer"
import { useT } from "@/i18n"
import { grantsOf, inviteTarget, type Member } from "@/model/members"
import { Input } from "@zeabur-oss/design-system/components/input"

interface Person {
  username: string
  displayName: string
  admin: boolean
  chosen: Chosen
}

/** Invites a person: who they are and their rights, then the plan, then the link, in one drawer. */
export function InviteDrawer({
  members,
  projectRoles,
  project,
  onClose,
}: {
  members: readonly Member[]
  projectRoles: boolean
  /** A project picked to start with, and the role it starts with there. */
  project?: { name: string; role: Schemas.ProjectRole }
  onClose: () => void
}) {
  const t = useT()
  const [person, setPerson] = useState<Person>(() => ({
    username: "",
    displayName: "",
    admin: false,
    chosen: new Map(project && projectRoles ? [[project.name, project.role]] : []),
  }))
  const [reviewing, setReviewing] = useState(false)
  const [link, setLink] = useState<SetupLink>()
  const plan = useMemberPlan(
    reviewing
      ? {
          op: "invite",
          username: person.username,
          displayName: person.displayName.trim() || null,
          admin: person.admin,
          projects: person.admin ? [] : grantsOf(person.chosen),
        }
      : undefined,
    {
      consequence: person.admin ? t("roles.becomesAdmin", person.username) : undefined,
      lines: useInviteLines()(person, projectRoles),
      action: t("invite.action", person.username),
      onBack: () => setReviewing(false),
      onApplied: (applied) => (applied.link ? setLink(applied.link) : onClose()),
    },
    onClose,
  )
  const shown = useLinkShown(link, person.displayName.trim() || person.username, onClose)
  return (
    <StepDrawer
      title={t("invite.title")}
      step={shown ?? plan}
      onClose={onClose}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={() => setReviewing(true)}
          disabled={inviteTarget(members, person.username) !== "new"}
        />
      }
    >
      <div className="flex flex-col gap-6">
        <Names members={members} person={person} onPerson={setPerson} />
        <AccessFields
          projectRoles={projectRoles}
          admin={person.admin}
          onAdmin={(admin) => setPerson({ ...person, admin })}
          chosen={person.chosen}
          onChosen={(chosen) => setPerson({ ...person, chosen })}
        />
      </div>
    </StepDrawer>
  )
}

/** What an invitation gives, in the plan's words. */
function useInviteLines(): (person: Person, projectRoles: boolean) => string[] {
  const t = useT()
  const roleLine = useRoleLine()
  return ({ username, admin, chosen }, projectRoles) => {
    const rights =
      chosen.size > 0
        ? t("members.plan.gets", username, roleLine(grantsOf(chosen)))
        : t("members.plan.noProjects", username)
    return [
      t("members.plan.adds", username),
      ...(admin || !projectRoles ? [] : [rights]),
      t("members.plan.link"),
    ]
  }
}

function Names({
  members,
  person,
  onPerson,
}: {
  members: readonly Member[]
  person: Person
  onPerson: (person: Person) => void
}) {
  const t = useT()
  const { username, displayName } = person
  const problems = {
    new: [],
    invalid: username === "" ? [] : [t("invite.invalid")],
    existing: [t("invite.taken", username)],
  }
  return (
    <>
      <FormField
        label={t("invite.username")}
        hint={t("invite.usernameHint")}
        errors={problems[inviteTarget(members, username)]}
      >
        <TrimmedInput
          mono
          value={username}
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          onValue={(next) => onPerson({ ...person, username: next })}
        />
      </FormField>
      <FormField
        label={
          <>
            {t("invite.displayName")}{" "}
            <span className="font-normal text-secondary">{t("invite.optional")}</span>
          </>
        }
      >
        <Input
          value={displayName}
          autoComplete="off"
          onChange={(event) => onPerson({ ...person, displayName: event.target.value })}
        />
      </FormField>
    </>
  )
}
