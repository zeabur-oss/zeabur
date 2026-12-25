// One API token in one drawer: when it ends and its renewal, its access, and deleting it.
import { useState } from "react"
import { toast } from "sonner"

import { refreshMembers, type MemberChange } from "@/api/members"
import { GateTip, type Gate } from "@/components/gate"
import { ProjectRoles, useAccessWords, type Chosen } from "@/components/members/access"
import { StepDrawer } from "@/components/members/frame"
import { MemberPlan, useMemberPlan, type PlanWords } from "@/components/members/member-plan"
import { Lifetime, TokenExpiry, TokenProjects } from "@/components/members/token-parts"
import { TokenRights } from "@/components/members/token-rights"
import { useTokenShown } from "@/components/members/token-shown"
import { ReviewFooter } from "@/components/plan/plan-drawer"
import { useT } from "@/i18n"
import { DEFAULT_LIFETIME, expired, type ApiToken, type IssuedToken } from "@/model/api-tokens"
import { accessChanged, chosenOf, grantsOf } from "@/model/members"
import { Button } from "@zeabur-oss/design-system/components/button"

type Review = "access" | "renew"

/** What the programs that use the token meet when it is renewed. */
const renewAbout = ({ expiresAt }: ApiToken) =>
  expired(expiresAt, Date.now()) ? "apiTokens.renewExpired" : "apiTokens.renewAbout"

/** The change under review, and what it does to the programs that use the token. */
function useTokenChange(): (
  token: ApiToken,
  review: Review,
  chosen: Chosen,
  seconds: number,
) => { change: MemberChange } & Pick<
  PlanWords,
  "consequence" | "lines" | "action" | "destructive"
> {
  const t = useT()
  const accessWords = useAccessWords()
  return (token, review, chosen, seconds) => {
    const { name, projects } = token
    if (review === "renew")
      return {
        change: { op: "renewToken", name, expirationSeconds: seconds },
        lines: [
          t("apiTokens.plan.renew", name),
          t("apiTokens.plan.lasts", t("apiTokens.lasts", seconds)),
          t(renewAbout(token)),
        ],
        action: t("apiTokens.renew"),
      }
    const { losses, gains } = accessWords(
      name,
      { role: "member", projects },
      { admin: false, chosen },
    )
    return {
      change: { op: "tokenAccess", name, projects: grantsOf(chosen) },
      consequence: losses.length > 0 ? t("common.sentences", losses) : undefined,
      lines: [...gains, t("apiTokens.plan.keepsToken")],
      action: t("roles.save"),
      destructive: losses.length > 0,
    }
  }
}

export function TokenDrawer({
  token,
  projectRoles,
  manage,
  onClose,
}: {
  token: ApiToken
  projectRoles: boolean
  manage: Gate
  onClose: () => void
}) {
  const t = useT()
  const tokenChange = useTokenChange()
  const [chosen, setChosen] = useState<Chosen>(() => chosenOf(token))
  const [seconds, setSeconds] = useState(DEFAULT_LIFETIME)
  const [review, setReview] = useState<Review>()
  const [issued, setIssued] = useState<IssuedToken>()
  const { change, ...words } = tokenChange(token, review ?? "access", chosen, seconds)
  const plan = useMemberPlan(
    review ? change : undefined,
    {
      ...words,
      onBack: () => setReview(undefined),
      onApplied: (applied) => {
        if (applied.issued) return setIssued(applied.issued)
        toast.success(t("roles.saved", token.name))
        onClose()
      },
    },
    onClose,
  )
  // The review says what the token loses, so it needs its access as it is now.
  const reviewAccess = () => {
    refreshMembers()
    setReview("access")
  }
  // A change of access not yet saved is still there once the new token is copied.
  const shown = useTokenShown(issued, () => {
    setIssued(undefined)
    setReview(undefined)
  })
  const changed = accessChanged({ role: "member", projects: token.projects }, false, chosen)
  return (
    <StepDrawer
      title={token.name}
      description={token.createdBy ? t("apiTokens.by", token.createdBy) : undefined}
      step={shown ?? plan}
      onClose={onClose}
      footer={changed ? <ReviewFooter onCancel={onClose} onReview={reviewAccess} /> : undefined}
    >
      <div className="flex flex-col gap-8">
        <Renewal
          token={token}
          seconds={seconds}
          onSeconds={setSeconds}
          manage={manage}
          onRenew={() => setReview("renew")}
        />
        <TokenRights name={token.name} />
        <Access
          token={token}
          editable={projectRoles && manage.open}
          chosen={chosen}
          onChosen={setChosen}
        />
        <Delete name={token.name} manage={manage} onDeleted={onClose} />
      </div>
    </StepDrawer>
  )
}

function Access({
  token: { projects },
  editable,
  chosen,
  onChosen,
}: {
  token: ApiToken
  editable: boolean
  chosen: Chosen
  onChosen: (chosen: Chosen) => void
}) {
  const t = useT()
  if (editable)
    return (
      <TokenProjects
        chosen={chosen}
        onChosen={onChosen}
        held={projects.map(({ project }) => project)}
        none={t("apiTokens.noneChosen")}
      />
    )
  return (
    <section className="flex flex-col gap-3 text-sm">
      <h3 className="font-medium">{t("roles.legend")}</h3>
      {projects.length > 0 ? <ProjectRoles projects={projects} /> : <p>{t("roles.none")}</p>}
    </section>
  )
}

function Renewal({
  token,
  seconds,
  onSeconds,
  manage,
  onRenew,
}: {
  token: ApiToken
  seconds: number
  onSeconds: (seconds: number) => void
  manage: Gate
  onRenew: () => void
}) {
  const t = useT()
  const late = expired(token.expiresAt, Date.now())
  return (
    <section className="flex flex-col gap-4 text-sm">
      <div className="font-medium">
        <TokenExpiry token={token} />
      </div>
      <Lifetime value={seconds} onChange={onSeconds} />
      <div className="flex items-center justify-between gap-3">
        <p className="text-pretty text-secondary">{t(renewAbout(token))}</p>
        <GateTip gate={manage}>
          <Button size="sm" variant={late ? "default" : "outline"} onClick={onRenew}>
            {t("apiTokens.renew")}
          </Button>
        </GateTip>
      </div>
    </section>
  )
}

function Delete({
  name,
  manage,
  onDeleted,
}: {
  name: string
  manage: Gate
  onDeleted: () => void
}) {
  const t = useT()
  const [asking, setAsking] = useState(false)
  return (
    <div className="flex items-center justify-between gap-3 border-t border-v2-border pt-4 text-sm">
      <p className="text-pretty text-secondary">{t("apiTokens.plan.revokes")}</p>
      <GateTip gate={manage}>
        <Button size="sm" variant="secondary-destructive" onClick={() => setAsking(true)}>
          {t("apiTokens.delete")}
        </Button>
      </GateTip>
      {asking ? (
        <MemberPlan
          title={t("apiTokens.deleteTitle", name)}
          change={{ op: "deleteToken", name }}
          consequence={t("apiTokens.plan.revokes")}
          lines={[t("apiTokens.plan.delete", name)]}
          action={t("apiTokens.delete")}
          destructive
          onClose={() => setAsking(false)}
          onApplied={() => {
            toast.success(t("apiTokens.deleted", name))
            onDeleted()
          }}
        />
      ) : null}
    </div>
  )
}
