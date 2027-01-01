import { useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { deployedTemplatesQuery } from "@/api/queries/create"
import { CopyButton } from "@/components/bits"
import { Problem } from "@/components/problem"
import { FactValue, OverviewFact } from "@/components/overview-card"
import { Mono, RevealValue, useReveal } from "@/components/reveal"
import { useT } from "@/i18n"

/** The account a template's service was deployed with, and the password Zeabur made for it. */
export function SignInFacts({
  project,
  service,
}: {
  project: string
  service: Pick<Schemas.Service, "kind" | "name" | "documentation">
}) {
  const deployed = useQuery({
    ...deployedTemplatesQuery(project),
    // Every template's service names its documentation.
    enabled: !!service.documentation,
    staleTime: 60_000,
  }).data?.items
  const signIn = deployed?.find(
    ({ main }) => main?.kind === service.kind && main.name === service.name,
  )?.signIn
  return signIn ? <SignIn project={project} signIn={signIn} /> : null
}

function SignIn({ project, signIn }: { project: string; signIn: Schemas.SignIn }) {
  const t = useT()
  const { account, password } = signIn
  const reveal = useReveal(project, password.name)
  const { values, problem } = reveal.secret ?? {}
  return (
    <>
      {account ? (
        <OverviewFact label={t("signIn.account")}>
          <FactValue>
            <Mono text={account} />
            <CopyButton value={account} of={t("signIn.account")} />
          </FactValue>
        </OverviewFact>
      ) : null}
      <OverviewFact label={t("signIn.password")}>
        <FactValue>
          <RevealValue value={values?.[password.key]?.value} reveal={reveal} />
        </FactValue>
        {problem ? <Problem problem={problem} /> : null}
      </OverviewFact>
    </>
  )
}
