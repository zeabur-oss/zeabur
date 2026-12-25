// One member in one drawer: their rights, how they sign in, and removing them.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import { toast } from "sonner"

import type { Schemas } from "@/api/client"
import { createSetupLink, membersQuery, type SetupLink } from "@/api/members"
import { Ago } from "@/components/bits"
import { gateOf, GateTip, type Gate } from "@/components/gate"
import {
  AccessFields,
  ProjectLabel,
  useAccessChange,
  useAccessLines,
  useProjectTitle,
  type Wanted,
} from "@/components/members/access"
import { PendingLink, SignInRow, SignInWays } from "@/components/members/credentials"
import { ConfirmDialog, LinksUnavailable } from "@/components/members/dialogs"
import { StepDrawer } from "@/components/members/frame"
import { useLinkShown, useNewLink } from "@/components/members/link"
import { MemberPlan, useMemberPlan } from "@/components/members/member-plan"
import { ReviewFooter } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"
import { Sheet } from "@/components/section"
import { useT } from "@/i18n"
import {
  accessChanged,
  chosenOf,
  linkState,
  losses,
  memberName,
  signInMethods,
  type Invitation,
  type Member,
} from "@/model/members"
import { Button } from "@zeabur-oss/design-system/components/button"

const open: Gate = { open: true }

export function PersonDrawer({
  member,
  links,
  setupLinks,
  projectRoles,
  onClose,
}: {
  member: Member
  /** The links made for them and not yet used. */
  links: readonly Invitation[]
  setupLinks: Schemas.SetupLinks
  projectRoles: boolean
  onClose: () => void
}) {
  const t = useT()
  const name = memberName(member)
  const manage = gateOf("changeMembers", useQuery(membersQuery).data?.canManage, "cluster")
  const [wanted, setWanted] = useState<Wanted>(() => ({
    admin: member.role === "admin",
    chosen: chosenOf(member),
  }))
  const [reviewing, setReviewing] = useState(false)
  const [link, setLink] = useState<SetupLink>()
  const { change, ...words } = useAccessChange()(member, wanted)
  const plan = useMemberPlan(
    reviewing ? change : undefined,
    {
      ...words,
      action: t("roles.save"),
      onBack: () => setReviewing(false),
      onApplied: () => {
        toast.success(t("roles.saved", name))
        onClose()
      },
    },
    onClose,
  )
  // A change of rights not yet saved is still there once the link is copied.
  const shown = useLinkShown(link, name, () => setLink(undefined))
  return (
    <StepDrawer
      title={name}
      description={
        name === member.username ? undefined : <span translate="no">{member.username}</span>
      }
      step={shown ?? plan}
      onClose={onClose}
      footer={
        accessChanged(member, wanted.admin, wanted.chosen) ? (
          <ReviewFooter onCancel={onClose} onReview={() => setReviewing(true)} />
        ) : undefined
      }
    >
      <div className="flex flex-col gap-8">
        <Rights
          member={member}
          projectRoles={projectRoles}
          editable={member.canChangeAccess && manage.open}
          wanted={wanted}
          onWanted={setWanted}
        />
        <SignIn
          member={member}
          links={links}
          setupLinks={setupLinks}
          manage={manage}
          onLink={setLink}
        />
        {member.canRemove ? <Remove member={member} manage={manage} onRemoved={onClose} /> : null}
      </div>
    </StepDrawer>
  )
}

function Remove({
  member,
  manage,
  onRemoved,
}: {
  member: Member
  manage: Gate
  onRemoved: () => void
}) {
  const t = useT()
  const [asking, setAsking] = useState(false)
  const name = memberName(member)
  return (
    <div className="flex items-center justify-between gap-3 border-t border-v2-border pt-4 text-sm">
      <p className="text-secondary">{t("remove.stays")}</p>
      <GateTip gate={manage}>
        <Button size="sm" variant="secondary-destructive" onClick={() => setAsking(true)}>
          {t("members.remove")}
        </Button>
      </GateTip>
      {asking ? (
        <MemberPlan
          title={t("remove.title", name)}
          change={{ op: "remove", username: member.username }}
          consequence={t("remove.consequence", name)}
          lines={[t("remove.bindings", `zeabur:${member.username}`), t("reset.tokens")]}
          action={t("remove.action", name)}
          destructive
          onClose={() => setAsking(false)}
          onApplied={() => {
            toast.success(t("remove.done", name))
            onRemoved()
          }}
        />
      ) : null}
    </div>
  )
}

function Rights({
  member,
  projectRoles,
  editable,
  wanted,
  onWanted,
}: {
  member: Member
  projectRoles: boolean
  editable: boolean
  wanted: Wanted
  onWanted: (wanted: Wanted) => void
}) {
  if (!editable) return <RightsShown member={member} />
  return (
    <AccessFields
      projectRoles={projectRoles}
      admin={wanted.admin}
      onAdmin={(admin) => onWanted({ ...wanted, admin })}
      chosen={wanted.chosen}
      onChosen={(chosen) => onWanted({ ...wanted, chosen })}
      held={(member.projects ?? []).map((p) => p.project)}
    />
  )
}

/** Rights that cannot be changed here: your own, those that could not be read, and everyone's
 * for a person who may not change members. */
function RightsShown({ member }: { member: Member }) {
  const t = useT()
  const lines = useAccessLines()(member)
  const title = useProjectTitle()
  const projects = member.projects ?? []
  return (
    <section className="flex flex-col gap-3 text-sm">
      <h3 className="font-medium">{t("roles.legend")}</h3>
      {projects.length > 0 ? (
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
      ) : (
        lines.map((line) => <p key={line}>{line}</p>)
      )}
      {member.you ? <p className="type-meta text-secondary">{t("roles.ownKept")}</p> : null}
    </section>
  )
}

function SignIn({
  member,
  links,
  setupLinks,
  manage,
  onLink,
}: {
  member: Member
  links: readonly Invitation[]
  setupLinks: Schemas.SetupLinks
  manage: Gate
  onLink: (link: SetupLink) => void
}) {
  const t = useT()
  const ways = signInMethods(member)
  const ready = linkState(setupLinks) === "ready"
  return (
    <section className="flex flex-col gap-3">
      <h3 className="text-sm font-medium">{t("members.signIn")}</h3>
      {member.disabled ? (
        <p className="type-body text-secondary">{t("members.disabledHint")}</p>
      ) : null}
      <Sheet>
        <SignInWays member={member} />
        {ways === 0 && links.length === 0 ? <SignInRow title={t("members.notSetUp")} /> : null}
        {links.map((invitation) => (
          <PendingLink key={invitation.name} invitation={invitation} />
        ))}
        <NewLink
          member={member}
          pending={links.length > 0}
          ready={ready && !member.disabled}
          manage={manage}
          onLink={onLink}
        />
        {member.you || (ways === 0 && member.sessions === 0) ? null : (
          <Reset member={member} ready={ready} manage={manage} onLink={onLink} />
        )}
      </Sheet>
      <LinksUnavailable links={setupLinks} />
      <LastSignIn member={member} />
    </section>
  )
}

function LastSignIn({ member: { lastSignInAt, sessions } }: { member: Member }) {
  const t = useT()
  if (!lastSignInAt && sessions === 0) return null
  return (
    <p className="flex flex-wrap gap-x-3 type-meta text-secondary">
      {lastSignInAt ? (
        <span>
          {t("members.column.lastSignIn")} <Ago iso={lastSignInAt} />
        </span>
      ) : null}
      <span className="tabular-nums">{t("reset.sessions", sessions)}</span>
    </p>
  )
}

/** What a new link is for: it ends an earlier one, sets up sign-in, or adds another way. */
function newLinkAbout(member: Member, pending: boolean) {
  if (pending) return "members.newLinkEnds"
  const ways = signInMethods(member)
  if (ways === 0) return "members.newLinkSend"
  if (ways > 1) return "members.addDeviceHint"
  return member.you ? "account.backup" : "members.onlyOneHint"
}

function NewLink({
  member,
  pending,
  ready,
  manage,
  onLink,
}: {
  member: Member
  /** An earlier link still works. */
  pending: boolean
  ready: boolean
  manage: Gate
  onLink: (link: SetupLink) => void
}) {
  const t = useT()
  const create = useNewLink(onLink)
  return (
    <SignInRow
      title={t(signInMethods(member) === 0 ? "members.newLink" : "members.addDevice")}
      about={
        <>
          <p>{t(newLinkAbout(member, pending))}</p>
          {create.isError ? <Problem error={create.error} /> : null}
        </>
      }
    >
      <GateTip gate={member.you ? open : manage}>
        <Button
          size="sm"
          variant="outline"
          disabled={!ready}
          loading={create.isPending}
          onClick={() => create.mutate(member.username)}
        >
          {t("invite.create")}
        </Button>
      </GateTip>
    </SignInRow>
  )
}

/** For a device lost or stolen: removes every way to sign in, then makes a link. */
function Reset({
  member,
  ready,
  manage,
  onLink,
}: {
  member: Member
  ready: boolean
  manage: Gate
  onLink: (link: SetupLink) => void
}) {
  const t = useT()
  const [asking, setAsking] = useState(false)
  const name = memberName(member)
  const lost = losses(member)
  const parts = [
    lost.passkeys > 0 ? t("reset.passkeys", lost.passkeys) : "",
    lost.linked > 0 ? t("reset.linked", lost.linked) : "",
    lost.password ? t("reset.password") : "",
    lost.sessions > 0 ? t("reset.sessions", lost.sessions) : "",
  ].filter(Boolean)
  return (
    <SignInRow title={t("members.lost")} about={t("members.lostHint")}>
      <GateTip gate={manage}>
        <Button
          size="sm"
          variant="secondary-destructive"
          disabled={!ready}
          onClick={() => setAsking(true)}
        >
          {t("reset.action")}
        </Button>
      </GateTip>
      {asking ? (
        <ConfirmDialog
          title={t("reset.title", name)}
          consequence={t("reset.consequence", name, t("common.list", parts))}
          lines={[t("reset.link", name), t("reset.tokens")]}
          action={t("reset.action")}
          run={async () => onLink(await createSetupLink(member.username, true))}
          onClose={() => setAsking(false)}
        />
      ) : null}
    </SignInRow>
  )
}
