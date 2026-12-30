import { Link } from "@tanstack/react-router"
import PlugsConnectedIcon from "~icons/ph/plugs-connected"
import { GateTip } from "@/components/gate"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useT } from "@/i18n"
import { databaseLink } from "@/lib/place"
import type { DatabaseSummary } from "@/model/databases"
import type { Gate } from "@/components/gate"

/** At phone width the label does not fit next to the other header actions. */
export function ConnectButton({ gate, onClick }: { gate: Gate; onClick: () => void }) {
  const t = useT()
  return (
    <>
      <GateTip gate={gate} className="max-sm:hidden">
        <Button variant="outline" size="sm" className="max-sm:hidden" onClick={onClick}>
          <PlugsConnectedIcon aria-hidden="true" data-icon="inline-start" />
          {t("connect.addToService")}
        </Button>
      </GateTip>
      <GateTip gate={gate} className="sm:hidden">
        <Button
          variant="outline"
          size="icon-sm"
          className="sm:hidden"
          aria-label={t("connect.addToService")}
          onClick={onClick}
        >
          <PlugsConnectedIcon aria-hidden="true" />
        </Button>
      </GateTip>
    </>
  )
}

/** A variable a database gives: its name, linking to it; the Secret and key behind it on hover. */
export function FromDatabase({
  project,
  database,
  detail,
}: {
  project: string
  database: DatabaseSummary
  detail?: string
}) {
  const t = useT()
  const link = (
    <Link
      {...databaseLink(project, database)}
      className="inline-flex min-w-0 items-center gap-1 truncate type-meta text-secondary hover:underline"
    >
      <PlugsConnectedIcon className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
      <span className="truncate">{t("vars.fromDatabase", database.name)}</span>
    </Link>
  )
  return detail ? <Tooltip content={detail}>{link}</Tooltip> : link
}
