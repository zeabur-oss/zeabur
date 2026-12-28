import WarningIcon from "~icons/ph/warning"

import { useProjectTitle } from "@/components/members/access"
import { useT, type Translate } from "@/i18n"
import type { Outcome as Done, Undone } from "@/model/ai-builder"
import type { Schemas } from "@/api/client"
import { Alert, AlertDescription, AlertTitle } from "@zeabur-oss/design-system/components/alert"

export const issueText = (t: Translate, issue: Schemas.AiIssue) =>
  issue === "stagingFailed" ? t("aiBuilder.staging") : t(`aiBuilder.issue.${issue}`)

/** What is left in one project, in sentences. */
const left = (t: Translate, { issue, leftoverKeys, unusedKey, still }: Undone) =>
  t("common.sentences", [
    issue ? issueText(t, issue) : undefined,
    still ? t(still === "on" ? "aiBuilder.stillOn" : "aiBuilder.stillOff") : undefined,
    ...leftoverKeys.map((secret) => t("aiBuilder.leftover", secret)),
    unusedKey ? t("aiBuilder.unusedKey") : undefined,
  ])

/** What an apply did not do: which settings are in use now, and what is left in each project. */
export function Outcome({
  done: { kind, issue, undone },
  before,
  removing = false,
}: {
  done: Done
  /** Settings were in use before. */
  before: boolean
  removing?: boolean
}) {
  const t = useT()
  const title = useProjectTitle()
  const now = removing ? t("aiBuilder.keysKept") : t(before ? "aiBuilder.before" : "aiBuilder.none")
  return (
    <Alert role="alert" variant={kind === "failed" ? "destructive" : "warn"}>
      <WarningIcon aria-hidden="true" />
      <AlertTitle>{issue ? issueText(t, issue) : t("aiBuilder.unconfirmed")}</AlertTitle>
      {kind === "failed" || undone.length > 0 ? (
        <AlertDescription>
          {kind === "failed" ? <p>{now}</p> : null}
          <ul>
            {undone.map((p) => (
              <li key={p.project} className="wrap-anywhere">
                {t("aiBuilder.inProject", title(p.project), left(t, p))}
              </li>
            ))}
          </ul>
        </AlertDescription>
      ) : null}
    </Alert>
  )
}
