// Adds a person to a project: a member by picking them, anyone else by an invitation.
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { FormField } from "@/components/form-field"
import { useAccessChange, useRoles } from "@/components/members/access"
import { StepDrawer } from "@/components/members/frame"
import { InviteDrawer } from "@/components/members/invite"
import { useMemberPlan } from "@/components/members/member-plan"
import { ReviewFooter } from "@/components/plan/plan-drawer"
import { useT } from "@/i18n"
import { listItems } from "@/lib/status"
import {
  addableTo,
  chosenOf,
  linkState,
  memberName,
  type Member,
  type ProjectRole,
} from "@/model/members"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Combobox,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxList,
} from "@zeabur-oss/design-system/components/combobox"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

export function AddMemberDrawer({
  project,
  title,
  data,
  onAdded,
  onClose,
}: {
  project: string
  /** What people call the project. */
  title: string
  data: Schemas.MembersView
  onAdded: (name: string) => void
  onClose: () => void
}) {
  const t = useT()
  const accessChange = useAccessChange()
  const members = listItems(data.items) ?? []
  const [member, setMember] = useState<Member | null>(null)
  const [role, setRole] = useState<ProjectRole>(data.defaultRole)
  const [reviewing, setReviewing] = useState(false)
  const [inviting, setInviting] = useState(false)
  const wanted =
    member &&
    accessChange(member, { admin: false, chosen: new Map([...chosenOf(member), [project, role]]) })
  const plan = useMemberPlan(
    reviewing && wanted ? wanted.change : undefined,
    {
      lines: wanted?.lines ?? [],
      action: t("projectMembers.add"),
      onBack: () => setReviewing(false),
      onApplied: () => {
        if (member) onAdded(memberName(member))
        onClose()
      },
    },
    onClose,
  )
  if (inviting)
    return (
      <InviteDrawer
        members={members}
        projectRoles={data.projectRoles}
        chosen={new Map([[project, role]])}
        onClose={onClose}
      />
    )
  return (
    <StepDrawer
      title={t("projectMembers.addTo", title)}
      step={plan}
      onClose={onClose}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={() => setReviewing(true)}
          disabled={member === null}
        />
      }
    >
      <div className="flex flex-col gap-6">
        <MemberPicker members={addableTo(members, project)} member={member} onMember={setMember} />
        <RolePicker role={role} onRole={setRole} />
        <div className="flex items-center justify-between gap-3 border-t border-v2-border pt-4 text-sm">
          <p className="text-pretty text-secondary">{t("projectMembers.notYet")}</p>
          <Button
            size="sm"
            variant="outline"
            disabled={linkState(data.setupLinks) !== "ready"}
            onClick={() => setInviting(true)}
          >
            {t("members.invite")}
          </Button>
        </div>
      </div>
    </StepDrawer>
  )
}

function MemberPicker({
  members,
  member,
  onMember,
}: {
  members: Member[]
  member: Member | null
  onMember: (member: Member | null) => void
}) {
  const t = useT()
  if (members.length === 0)
    return <p className="text-sm text-secondary">{t("projectMembers.everyone")}</p>
  // The user name finds a person too, and tells two of one name apart.
  const label = (m: Member) =>
    memberName(m) === m.username ? m.username : `${memberName(m)} (${m.username})`
  return (
    <FormField label={t("projectMembers.member")}>
      <Combobox
        items={members}
        value={member}
        onValueChange={onMember}
        itemToStringLabel={label}
        isItemEqualToValue={(a: Member, b: Member) => a.username === b.username}
      >
        <ComboboxInput size="sm" placeholder={t("projectMembers.pick")} spellCheck={false} />
        <ComboboxContent>
          <ComboboxEmpty>{t("projectMembers.noMatch")}</ComboboxEmpty>
          <ComboboxList>
            {(m: Member) => (
              <ComboboxItem key={m.username} value={m}>
                <span translate="no">{label(m)}</span>
              </ComboboxItem>
            )}
          </ComboboxList>
        </ComboboxContent>
      </Combobox>
    </FormField>
  )
}

function RolePicker({ role, onRole }: { role: ProjectRole; onRole: (role: ProjectRole) => void }) {
  const t = useT()
  const roles = useRoles()
  return (
    <fieldset className="flex min-w-0 flex-col">
      <legend className="mb-2 text-sm font-medium">{t("projectMembers.role")}</legend>
      <RadioGroup
        value={role}
        onValueChange={(value) => {
          const next = roles.find((r) => r.value === value)
          if (next) onRole(next.value)
        }}
      >
        {roles.map(({ value, label, hint }) => (
          <RadioOption key={value} value={value} label={label} description={hint} />
        ))}
      </RadioGroup>
    </fieldset>
  )
}
