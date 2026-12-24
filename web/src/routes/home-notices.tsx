// What Home lists besides the problems of the services: versions, backups, members and API tokens,
// each only when a person has to act. The judgements are the ones of the pages the rows open.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import type { Schemas } from "@/api/client"
import { membersQuery } from "@/api/members"
import { clusterBackupsQuery } from "@/api/queries"
import { usePages } from "@/components/gate"
import { useT, type Translate } from "@/i18n"
import { listItems } from "@/lib/status"
import { expired } from "@/model/api-tokens"
import { lockedOut } from "@/model/members"
import { useUrgentVersions, type ClusterItem } from "@/routes/cluster/attention"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"

export interface Notices {
  items: ClusterItem[]
  pending: boolean
  /** Some could not be read, so one may be missing. */
  partial: boolean
}

const button = buttonVariants({ variant: "outline", size: "sm" })

export function useNotices(): Notices {
  const t = useT()
  const versions = useUrgentVersions()
  const backupsPage = usePages(["backups"])
  const membersPage = usePages(["members"])
  // Read once, for the people who may open these pages.
  const backups = useQuery({
    ...clusterBackupsQuery,
    enabled: backupsPage.open,
    refetchInterval: false,
  })
  const members = useQuery({ ...membersQuery, enabled: membersPage.open })
  const verdict = backups.data?.verdict
  return {
    items: [
      ...versions.items.map((item) => ({ ...item, link: item.link ?? <ClusterLink /> })),
      ...(verdict?.health === "fail" ? [backupItem(t, verdict)] : []),
      ...(members.data ? memberItems(t, members.data, Date.now()) : []),
    ],
    pending:
      versions.pending ||
      backupsPage.pending ||
      membersPage.pending ||
      (backupsPage.open && backups.isPending) ||
      (membersPage.open && members.isPending),
    partial: versions.failed || backups.isError || members.isError || verdict?.state === "unknown",
  }
}

function ClusterLink() {
  const t = useT()
  return (
    <Link to="/cluster" className={button}>
      {t("home.openCluster")}
    </Link>
  )
}

const backupItem = (t: Translate, verdict: Schemas.BackupVerdict): ClusterItem => ({
  key: "backups",
  health: "warn",
  text: t(`clusterBackups.verdict.${verdict.state as "failed"}`),
  detail: verdict.backup ?? undefined,
  link: (
    <Link to="/cluster/backups" className={button}>
      {t("home.openBackups")}
    </Link>
  ),
})

function memberItems(t: Translate, members: Schemas.MembersView, now: number): ClusterItem[] {
  const invitations = listItems(members.invitations)
  // Without every credential and invitation, no one can be said to have none.
  const out =
    invitations && members.errors.length === 0
      ? lockedOut({ items: members.items, invitations }, now)
      : []
  const tokens = (listItems(members.apiTokens) ?? [])
    .filter((token) => expired(token.expiresAt, now))
    .map((token) => token.name)
  const link = (hash?: string) => (
    <Link to="/members" hash={hash} className={button}>
      {t(hash ? "home.openTokens" : "home.openMembers")}
    </Link>
  )
  const named = (names: string[]) =>
    names.length > 1 ? names.map((name) => ({ key: name, label: name })) : undefined
  return [
    ...(out.length > 0
      ? [
          {
            key: "locked-out",
            health: "warn" as const,
            text: t("home.lockedOut", out.length, out[0] ?? ""),
            detail: t("home.lockedOut.fix"),
            members: named(out),
            link: link(),
          },
        ]
      : []),
    ...(tokens.length > 0
      ? [
          {
            key: "expired-tokens",
            health: "warn" as const,
            text: t("home.expiredTokens", tokens.length, tokens[0] ?? ""),
            detail: t("home.expiredTokens.fix"),
            members: named(tokens),
            link: link("api-tokens"),
          },
        ]
      : []),
  ]
}
