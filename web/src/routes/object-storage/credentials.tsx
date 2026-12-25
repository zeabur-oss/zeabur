// What an S3 client needs for one key of an object store.
import type { Schemas } from "@/api/client"
import { Details, Plain, SecretValue } from "@/components/connection"
import { Problem } from "@/components/problem"
import { useReveal } from "@/components/reveal"
import { useT } from "@/i18n"
import { endpointOf, REGION } from "@/model/object-storage"

export function Credentials({
  project,
  connection: c,
  accessKey,
  endpoint = endpointOf(c),
}: {
  project: string
  connection: Schemas.DatabaseConnection
  /** The key's ID, which is no secret. */
  accessKey?: string | null
  /** Another way to the gateway, such as a forwarded port. */
  endpoint?: string
}) {
  const t = useT()
  const reveal = useReveal(project, c.secretName)
  const id = accessKey ?? reveal.secret?.values?.[c.usernameKey ?? ""]?.value
  return (
    <>
      <Details>
        <Plain label={t("s3.endpoint")} value={endpoint} />
        <Plain label={t("s3.region")} value={REGION} />
        {id ? <Plain label={t("s3.accessKey")} value={id} /> : null}
        <SecretValue
          label={t("s3.secretKey")}
          reveal={reveal}
          text={(values) => values?.[c.passwordKey]?.value ?? "<password>"}
        />
      </Details>
      {reveal.secret?.problem ? (
        <Problem problem={reveal.secret.problem} what={c.secretName} />
      ) : null}
    </>
  )
}
