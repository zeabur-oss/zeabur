import { useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { deployedTemplatesQuery } from "@/api/queries"
import { CopyButton } from "@/components/bits"
import { Problem } from "@/components/problem"
import { Fact } from "@/components/section"
import { Mono, RevealValue, useReveal } from "@/components/store-detail"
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
        <Fact label={t("signIn.account")}>
          <Mono text={account} />
          <CopyButton value={account} of={t("signIn.account")} />
        </Fact>
      ) : null}
      <Fact label={t("signIn.password")}>
        <span className="flex min-w-0 flex-1 flex-col gap-2">
          <span className="flex min-w-0 items-center gap-2">
            <RevealValue value={values?.[password.key]?.value} reveal={reveal} />
          </span>
          {problem ? <Problem problem={problem} /> : null}
        </span>
      </Fact>
    </>
  )
}
