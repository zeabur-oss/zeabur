// What was found wrong with a service, in one line, the same on every page.
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { behaviorOf } from "@/model/alerts"
import { healthOf, type Findings } from "@/model/findings"
import { totalOf, worstOf } from "@/model/vulnerabilities"

/** What an alert's rule says was done; the rule's own name when Zeabur has no words for it. */
export function Behavior({ rule }: { rule: string }) {
  const t = useT()
  const behavior = behaviorOf(rule)
  return behavior ? (
    t(`alerts.did.${behavior}`)
  ) : (
    <span lang="en" translate="no">
      {rule}
    </span>
  )
}

/** The suspicious behavior, the worst vulnerabilities and the secrets; nothing when none. What it did
 * more than 7 days ago comes last. `note` stands under it. */
export function FindingsLine({ findings, note }: { findings: Findings; note?: string }) {
  const t = useT()
  const { alerts, vulnerabilities, secrets } = findings
  const health = healthOf(findings)
  if (!health) return null
  const worst = worstOf(vulnerabilities)
  const exposed = totalOf(secrets)
  const behaviors = alerts ? t("findings.behaviors", alerts.count) : ""
  const parts = [
    alerts?.recent ? behaviors : "",
    worst ? t(`findings.vulnerabilities.${worst}`, vulnerabilities[worst]) : "",
    exposed > 0 ? t("vuln.secretCount", exposed) : "",
    alerts?.recent ? "" : behaviors,
  ].filter(Boolean)
  return (
    <span className="flex min-w-0 items-start gap-2">
      <StatusDot health={health} className="mt-1.5" />
      <span className="flex min-w-0 flex-col">
        {t("findings.line", parts)}
        {note ? <span className="break-words text-secondary">{note}</span> : null}
      </span>
    </span>
  )
}
