// Falco's alerts of the servers as a list, newest first: the rule, where it fired and the command,
// with Falco's own sentence behind a disclosure.
import CaretRightIcon from "~icons/ph/caret-right"

import { Ago } from "@/components/bits"
import { StatusDot } from "@/components/status"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { useT } from "@/i18n"
import { alertHealth, type Alert } from "@/model/alerts"

export function AlertList({ alerts, limit }: { alerts: Alert[]; limit?: number }) {
  const t = useT()
  const shown = limit ? alerts.slice(0, limit) : alerts
  return (
    <ol className="flex flex-col" aria-label={t("alerts.nodes")}>
      {shown.map((alert) => (
        <li
          key={`${alert.origin.namespace ?? ""}/${alert.origin.name}/${alert.origin.fieldPath ?? ""}`}
          className="grid grid-cols-event gap-x-3 border-t border-rule py-2.5"
        >
          <StatusDot health={alertHealth[alert.severity]} className="mt-1.5" />
          <div className="flex min-w-0 flex-col gap-0.5">
            <div className="flex min-w-0 flex-wrap items-center gap-x-2 text-sm">
              <span className="font-semibold" lang="en" translate="no">
                {alert.rule}
              </span>
              <span className="type-meta text-muted-foreground">
                {t(`alerts.severity.${alert.severity}`)}
              </span>
              {alert.count > 1 ? (
                <span className="type-meta text-muted-foreground">×{alert.count}</span>
              ) : null}
            </div>
            <div className="flex min-w-0 flex-wrap items-center gap-x-1.5 type-meta text-muted-foreground">
              {alert.pod || alert.container ? (
                <span className="min-w-0 truncate font-mono" translate="no">
                  {[alert.pod, alert.container].filter(Boolean).join(t("common.sep"))}
                </span>
              ) : null}
            </div>
            {alert.command ? (
              <code className="truncate type-mono text-muted-foreground" translate="no">
                {alert.command}
              </code>
            ) : null}
            <Collapsible>
              <CollapsibleTrigger variant="disclosure">
                <CaretRightIcon aria-hidden="true" />
                {t("alerts.output")}
              </CollapsibleTrigger>
              <CollapsibleContent>
                <p className="pt-1 type-mono break-words" lang="en" translate="no">
                  {alert.output}
                </p>
              </CollapsibleContent>
            </Collapsible>
          </div>
          <Ago iso={alert.happenedAt} className="type-meta text-muted-foreground" />
        </li>
      ))}
    </ol>
  )
}

/** The servers' alerts share one report, which keeps only the newest, so the list says so. */
export function RecentNote() {
  const t = useT()
  return <p className="type-meta text-muted-foreground">{t("alerts.recentNodes")}</p>
}
