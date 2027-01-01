// What Home lists besides the problems of the services: versions, backups, members and API tokens,
// each only when a person has to act. The judgements are the ones of the pages the rows open.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import { isStatus, type Schemas } from "@/api/client"
import { membersQuery } from "@/api/members"
import { clusterBackupsQuery } from "@/api/queries/backups"
import { useT, type Translate } from "@/i18n"
import { verdictWords } from "@/model/backup-verdict"
import { accessToFix } from "@/model/home-access"
import { useUrgentVersions, type ClusterItem } from "@/components/cluster-attention"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"

export interface Notices {
  items: ClusterItem[]
  pending: boolean
  partial: string[]
}

const button = buttonVariants({ variant: "outline", size: "sm" })

export function useNotices(): Notices {
  const t = useT()
  const versions = useUrgentVersions()
  const backups = useQuery({
    ...clusterBackupsQuery,
    refetchInterval: false,
    refetchOnWindowFocus: false,
  })
  const members = useQuery(membersQuery)
  const verdict = backups.data?.verdict
  const access = members.data && accessToFix(members.data, Date.now())
  return {
    items: [
      ...versions.items.map((item) => ({ ...item, link: item.link ?? <ClusterLink /> })),
      ...backupItems(t, verdict),
      ...(access ? accessItems(t, access) : []),
    ],
    pending: versions.pending || backups.isPending || members.isPending,
    // What a person may not read is not theirs to act on.
    partial: [
      versions.failed ? t("cluster.whatUpgrades") : "",
      failed(backups.error) || (verdict?.state === "unknown" && verdict.error?.code !== 403)
        ? t("cluster.backups")
        : "",
      failed(members.error) || access?.unread ? t("members.title") : "",
    ].filter(Boolean),
  }
}

const failed = (error: Error | null) => error !== null && !isStatus(error, 403)

function ClusterLink() {
  const t = useT()
  return (
    <Link to="/cluster" className={button}>
      {t("home.openCluster")}
    </Link>
  )
}

function backupItems(t: Translate, verdict?: Schemas.BackupVerdict): ClusterItem[] {
  if (verdict?.health !== "fail" && verdict?.state !== "partial") return []
  return [
    {
      key: "backups",
      health: verdict.health,
      text: verdictWords(t, verdict),
      detail: verdict.backup ?? undefined,
      link: (
        <Link to="/cluster/backups" className={button}>
          {t("home.openBackups")}
        </Link>
      ),
    },
  ]
}

function accessItems(
  t: Translate,
  { lockedOut, expiredTokens }: ReturnType<typeof accessToFix>,
): ClusterItem[] {
  const items: ClusterItem[] = []
  if (lockedOut.length > 0)
    items.push({
      key: "locked-out",
      health: "warn",
      text: t("home.lockedOut", lockedOut.length, lockedOut[0] ?? ""),
      detail: t("home.lockedOut.fix"),
      members: named(lockedOut),
      link: (
        <Link to="/members" className={button}>
          {t("home.openMembers")}
        </Link>
      ),
    })
  if (expiredTokens.length > 0)
    items.push({
      key: "expired-tokens",
      health: "warn",
      text: t("home.expiredTokens", expiredTokens.length, expiredTokens[0] ?? ""),
      detail: t("home.expiredTokens.fix"),
      members: named(expiredTokens),
      link: (
        <Link to="/members/tokens" className={button}>
          {t("home.openTokens")}
        </Link>
      ),
    })
  return items
}

/** The names behind the disclosure when there are several. */
const named = (names: string[]) =>
  names.length > 1 ? names.map((name) => ({ key: name, label: name })) : undefined
