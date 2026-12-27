import { useMutation } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"
import { toast } from "sonner"

import { refreshMembers, removeCredential, revokeInvitation } from "@/api/members"
import { Ago } from "@/components/bits"
import { ConfirmDialog } from "@/components/members/dialogs"
import { Problem } from "@/components/problem"
import { useI18n, useT } from "@/i18n"
import { formatAgo, formatDate, formatTime } from "@/lib/format"
import {
  memberName,
  passkeyKept,
  type Invitation,
  type Member,
  type Passkey,
} from "@/model/members"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

/** One line of a member's sign-in: what it is, about it, and what to do. */
export function SignInRow({
  title,
  about,
  children,
}: {
  title: ReactNode
  about?: ReactNode
  children?: ReactNode
}) {
  return (
    <div className="flex min-w-0 items-center gap-3 px-4 py-2.5 text-sm">
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <p className="font-medium break-words text-main">{title}</p>
        {about ? <div className="type-meta text-pretty text-secondary">{about}</div> : null}
      </div>
      {children}
    </div>
  )
}

/** What a way to sign in is, when it was added and when it was last used, as far as Zeabur
 * Identity records them. */
function About({
  kind,
  createdAt,
  lastUsedAt,
}: {
  kind?: string
  createdAt?: string | null
  lastUsedAt?: string | null
}) {
  const t = useT()
  const { locale } = useI18n()
  return (
    <span className="flex flex-wrap gap-x-3">
      {kind ? <span>{kind}</span> : null}
      {createdAt ? <span>{t("passkey.added", formatDate(createdAt, locale))}</span> : null}
      {lastUsedAt ? (
        <span>
          {t("passkey.lastUsed")} <Ago iso={lastUsedAt} />
        </span>
      ) : null}
    </span>
  )
}

/** Each way a member can sign in, oldest passkey first. */
export function SignInWays({ member }: { member: Member }) {
  const t = useT()
  return (
    <>
      {member.passkeys.map((passkey) => (
        <PasskeyRow key={passkey.id} member={member} passkey={passkey} />
      ))}
      {member.linked.map((linked) => (
        <LinkedRow key={linked.id} member={member} linked={linked} />
      ))}
      {member.password ? (
        <SignInRow
          title={t(member.password.secondFactor ? "members.passwordWithCode" : "members.password")}
          about={
            <About createdAt={member.password.createdAt} lastUsedAt={member.password.lastUsedAt} />
          }
        />
      ) : null}
    </>
  )
}

function PasskeyRow({ member, passkey }: { member: Member; passkey: Passkey }) {
  const t = useT()
  const [removing, setRemoving] = useState(false)
  const name = passkey.label ?? t("passkey.unnamed")
  const remove = (
    <Button
      size="xs"
      variant="ghost"
      disabled={passkeyKept(member) !== undefined}
      onClick={() => setRemoving(true)}
    >
      {t("passkey.remove")}
    </Button>
  )
  return (
    <SignInRow
      title={name}
      about={
        <About
          kind={passkey.label ? t("passkey.unnamed") : undefined}
          createdAt={passkey.createdAt}
          lastUsedAt={passkey.lastUsedAt}
        />
      }
    >
      {passkeyKept(member) ? (
        <Tooltip content={t("passkey.lastKept")}>
          <span tabIndex={0}>{remove}</span>
        </Tooltip>
      ) : (
        remove
      )}
      {removing ? (
        <ConfirmDialog
          title={t("passkey.removeTitle", name)}
          consequence={
            member.you
              ? t("passkey.removeOwn", name)
              : t("passkey.removeOther", name, memberName(member))
          }
          lines={[t("members.sessionsEnd")]}
          action={t("passkey.removeAction")}
          done={t("passkey.removed")}
          run={() => removeCredential(member.username, passkey.id)}
          onClose={() => setRemoving(false)}
        />
      ) : null}
    </SignInRow>
  )
}

function LinkedRow({ member, linked }: { member: Member; linked: Member["linked"][number] }) {
  const t = useT()
  const [removing, setRemoving] = useState(false)
  return (
    <SignInRow
      title={<span translate="no">{linked.provider}</span>}
      about={
        <About
          kind={t("linked.kind")}
          createdAt={linked.createdAt}
          lastUsedAt={linked.lastUsedAt}
        />
      }
    >
      <Button size="xs" variant="ghost" onClick={() => setRemoving(true)}>
        {t("linked.remove")}
      </Button>
      {removing ? (
        <ConfirmDialog
          title={t("linked.removeTitle", linked.provider)}
          lines={[
            member.you
              ? t("linked.removeOwn", linked.provider)
              : t("linked.removeOther", memberName(member), linked.provider),
            t("members.sessionsEnd"),
          ]}
          action={t("linked.remove")}
          done={t("linked.removed")}
          run={() => removeCredential(member.username, linked.id)}
          onClose={() => setRemoving(false)}
        />
      ) : null}
    </SignInRow>
  )
}

/** A link made and not yet used. */
export function PendingLink({ invitation }: { invitation: Invitation }) {
  const t = useT()
  const { locale } = useI18n()
  return (
    <SignInRow
      title={t("members.pendingLink")}
      about={
        <Tooltip content={formatTime(invitation.expiresAt, locale)}>
          <time dateTime={invitation.expiresAt}>
            {t("members.expires", formatAgo(invitation.expiresAt, locale))}
          </time>
        </Tooltip>
      }
    >
      <RevokeLink name={invitation.name} />
    </SignInRow>
  )
}

export function RevokeLink({ name }: { name: string }) {
  const t = useT()
  const revoke = useMutation({
    mutationFn: () => revokeInvitation(name),
    onSuccess: () => {
      toast.success(t("members.revoked"))
      refreshMembers()
    },
  })
  return (
    <div className="flex flex-col items-end gap-2">
      <Button size="xs" variant="ghost" loading={revoke.isPending} onClick={() => revoke.mutate()}>
        {t("members.revoke")}
      </Button>
      {revoke.isError ? <Problem error={revoke.error} /> : null}
    </div>
  )
}
