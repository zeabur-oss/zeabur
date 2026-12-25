import { Ago } from "@/components/bits"
import { RowAction, RowFrame, RowName } from "@/components/members/page"
import { StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { memberName, signInMethods, type Invitation, type Member } from "@/model/members"
import { Avatar } from "@zeabur-oss/design-system/components/avatar"

/** A member in a table: who they are, `rights` as the table says them, and their last sign-in. */
export function MemberRow({
  member,
  rights,
  links,
  onOpen,
}: {
  member: Member
  rights: string[]
  /** Their links that still work; nothing when the links could not be read. */
  links: Invitation[] | undefined
  onOpen: () => void
}) {
  const t = useT()
  const name = memberName(member)
  return (
    <RowFrame
      who={
        <RowName
          icon={<Avatar size="sm" shape="circle" name={name} />}
          name={name}
          note={member.you ? t("members.you") : undefined}
          sub={name === member.username ? undefined : <span translate="no">{member.username}</span>}
          onOpen={onOpen}
        />
      }
      rights={rights}
      state={<SignInState member={member} links={links} />}
      action={<RowAction>{t(member.canChangeAccess ? "members.edit" : "members.view")}</RowAction>}
    />
  )
}

/** When they last signed in, or why they cannot yet, and what to know about the next time. */
function SignInState({ member, links }: { member: Member; links: Invitation[] | undefined }) {
  const t = useT()
  const ways = signInMethods(member)
  if (member.disabled) return <span>{t("members.disabled")}</span>
  if (ways === 0) return <NotSetUp links={links} />
  return (
    <>
      <span>
        <span className="md:hidden">{t("members.column.lastSignIn")} </span>
        <Ago iso={member.lastSignInAt} />
      </span>
      {ways === 1 ? <span className="type-meta">{t("members.onlyOne")}</span> : null}
      {links?.map((link) => (
        <LinkExpires key={link.name} link={link} />
      ))}
    </>
  )
}

function NotSetUp({ links }: { links: Invitation[] | undefined }) {
  const t = useT()
  const none = links?.length === 0
  return (
    <span className="flex items-start gap-2">
      <span className="flex h-5 shrink-0 items-center max-md:h-4">
        <StatusDot health={none ? "warn" : "idle"} />
      </span>
      <span className="flex min-w-0 flex-col gap-0.5">
        <span>{t("members.notSetUp")}</span>
        {none ? <span className="type-meta">{t("members.noLink")}</span> : null}
        {links?.map((link) => (
          <LinkExpires key={link.name} link={link} />
        ))}
      </span>
    </span>
  )
}

export function LinkExpires({ link }: { link: Invitation }) {
  const { t, locale } = useI18n()
  return (
    <span className="type-meta">{t("members.linkExpires", formatAgo(link.expiresAt, locale))}</span>
  )
}
