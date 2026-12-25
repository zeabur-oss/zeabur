import { useState } from "react"

import { FormField, TrimmedInput } from "@/components/form-field"
import { useRoleLine, type Chosen } from "@/components/members/access"
import { StepDrawer } from "@/components/members/frame"
import { useMemberPlan } from "@/components/members/member-plan"
import { Lifetime, TokenProjects } from "@/components/members/token-parts"
import { useTokenShown } from "@/components/members/token-shown"
import { ReviewFooter } from "@/components/plan/plan-drawer"
import { useT } from "@/i18n"
import { DEFAULT_LIFETIME, validName, type IssuedToken } from "@/model/api-tokens"
import { grantsOf } from "@/model/members"

interface Wanted {
  name: string
  chosen: Chosen
  seconds: number
}

export function CreateTokenDrawer({ onClose }: { onClose: () => void }) {
  const t = useT()
  const roleLine = useRoleLine()
  const [wanted, setWanted] = useState<Wanted>(() => ({
    name: "",
    chosen: new Map(),
    seconds: DEFAULT_LIFETIME,
  }))
  const [tried, setTried] = useState(false)
  const [reviewing, setReviewing] = useState(false)
  const [issued, setIssued] = useState<IssuedToken>()
  const { name, chosen, seconds } = wanted
  const projects = grantsOf(chosen)
  const plan = useMemberPlan(
    reviewing ? { op: "createToken", name, projects, expirationSeconds: seconds } : undefined,
    {
      lines: [
        t("members.plan.gets", name, roleLine(projects)),
        t("apiTokens.plan.lasts", t("apiTokens.lasts", seconds)),
      ],
      action: t("apiTokens.create"),
      onBack: () => setReviewing(false),
      onApplied: (applied) => (applied.issued ? setIssued(applied.issued) : onClose()),
    },
    onClose,
  )
  const shown = useTokenShown(issued, onClose)
  return (
    <StepDrawer
      title={t("apiTokens.createTitle")}
      step={shown ?? plan}
      onClose={onClose}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={() => {
            setTried(true)
            if (validName(name) && chosen.size > 0) setReviewing(true)
          }}
        />
      }
    >
      <TokenForm wanted={wanted} onWanted={setWanted} tried={tried} />
    </StepDrawer>
  )
}

function TokenForm({
  wanted,
  onWanted,
  tried,
}: {
  wanted: Wanted
  onWanted: (wanted: Wanted) => void
  /** Problems show once the person has asked for the review. */
  tried: boolean
}) {
  const t = useT()
  const { name, chosen, seconds } = wanted
  return (
    <div className="flex flex-col gap-8">
      <FormField
        label={t("apiTokens.name")}
        hint={t("apiTokens.nameHint")}
        errors={tried && !validName(name) ? [t("apiTokens.nameProblem")] : []}
      >
        <TrimmedInput
          size="sm"
          value={name}
          autoComplete="off"
          spellCheck={false}
          placeholder="github-actions"
          onValue={(next) => onWanted({ ...wanted, name: next })}
        />
      </FormField>
      <TokenProjects
        chosen={chosen}
        onChosen={(next) => onWanted({ ...wanted, chosen: next })}
        none={
          tried ? (
            <span role="alert" className="text-destructive">
              {t("apiTokens.needProject")}
            </span>
          ) : (
            t("apiTokens.needProject")
          )
        }
      />
      <Lifetime value={seconds} onChange={(next) => onWanted({ ...wanted, seconds: next })} />
    </div>
  )
}
