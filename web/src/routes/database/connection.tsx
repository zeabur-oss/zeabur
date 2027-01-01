// A database's Connection tab: the services that use it, and how to reach it.
import { CopyButton } from "@/components/bits"
import {
  CodeLine,
  ConnectedServices,
  ConnectionDetails,
  Detail,
  Details,
  FromComputer,
  Plain,
  SecretLine,
  SecretValue,
  Step,
  WithSecret,
} from "@/components/connection"
import { GroupRow } from "@/components/group"
import { Problem } from "@/components/problem"
import { useReveal } from "@/components/reveal"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { connectionUri, outside, withoutPassword } from "@/model/database-access"
import { operatorName, type Database } from "@/model/databases"

export function DatabaseConnection({ project, database }: { project: string; database: Database }) {
  const reveal = useReveal(project, database.connection.secretName)
  // Another operator's database can keep its sign-in where Zeabur does not look.
  const known = database.connection.secretName !== "" || withoutPassword(database)
  return (
    <div className="flex flex-col gap-5">
      <ConnectedServices project={project} database={database} />
      <ConnectionDetails
        cluster={<InCluster database={database} reveal={reveal} known={known} />}
        computer={
          known ? <Computer project={project} database={database} reveal={reveal} /> : undefined
        }
      />
      {reveal.secret?.problem ? (
        <Problem problem={reveal.secret.problem} what={database.connection.secretName} />
      ) : null}
    </div>
  )
}

type Reveal = ReturnType<typeof useReveal>

type Values = NonNullable<Reveal["secret"]>["values"]

/** The database with the user name its Secret holds, once that is read. */
const signedIn = (database: Database, values: Values): Database => {
  const c = database.connection
  const username = c.username ?? values?.[c.usernameKey ?? ""]?.value
  return { ...database, connection: { ...c, username } }
}

const passwordIn = (database: Database, values: Values) =>
  values?.[database.connection.passwordKey]?.value

function InCluster({
  database,
  reveal,
  known,
}: {
  database: Database
  reveal: Reveal
  known: boolean
}) {
  const t = useT()
  const c = database.connection
  const open = withoutPassword(database)
  const uri = (values?: Values) =>
    connectionUri(signedIn(database, values), passwordIn(database, values))
  const { username } = signedIn(database, reveal.secret?.values).connection
  return (
    <>
      {open ? (
        <div className="border-b border-main">
          <GroupRow
            lead={<StatusDot health="warn" />}
            title={t("db.noPassword")}
            sub={t("db.noPasswordHint")}
          />
        </div>
      ) : null}
      <Details>
        {open ? <Plain label={t("db.uri")} value={uri()} /> : null}
        {known && !open ? <WithSecret label={t("db.uri")} reveal={reveal} text={uri} /> : null}
        <Plain label={t("db.host")} value={c.host} />
        <Plain label={t("db.port")} value={String(c.port)} />
        {known ? (
          <SignIn database={database} username={username} reveal={reveal} />
        ) : (
          <Detail label={t("db.credentials")} mono={false}>
            {t(
              "db.credentialsIn",
              operatorName({ module: database.provider, engine: database.engine }),
            )}
          </Detail>
        )}
      </Details>
    </>
  )
}

/** The database, the user and the password. */
function SignIn({
  database,
  username,
  reveal,
}: {
  database: Database
  username?: string | null
  reveal: Reveal
}) {
  const t = useT()
  const c = database.connection
  if (withoutPassword(database)) return null
  return (
    <>
      {c.database ? <Plain label={t("db.database")} value={c.database} /> : null}
      {!c.database && database.engine === "mysql" ? (
        <Detail label={t("db.database")} mono={false}>
          {t("db.noDatabase")}
        </Detail>
      ) : null}
      {username ? <Plain label={t("db.username")} value={username} /> : null}
      {!username && c.usernameKey ? (
        <Detail label={t("db.username")} mono={false}>
          {t("db.inSecret", c.secretName)}
        </Detail>
      ) : null}
      <SecretValue
        label={t("db.password")}
        reveal={reveal}
        text={(values) => passwordIn(database, values) ?? "<password>"}
      />
    </>
  )
}

/** `kubectl port-forward`, then the connection string on the local port; for a person who may not
 * read Secrets here, also the commands that read the sign-in. */
function Computer({
  project,
  database,
  reveal,
}: {
  project: string
  database: Database
  reveal: Reveal
}) {
  const t = useT()
  const steps = outside(project, database)
  const reads = reveal.revealGate.open ? [] : steps.reads
  const uri = (values?: Values) => {
    const { username } = signedIn(database, values).connection
    const password = passwordIn(database, values)
    return steps.uri
      .replace("<username>", username ? encodeURIComponent(username) : "<username>")
      .replace("<password>", password ? encodeURIComponent(password) : "<password>")
  }
  return (
    <FromComputer project={project} forward={steps.forward}>
      {reads.map((read, i) => {
        const title = t(read.label === "username" ? "db.outside.username" : "db.outside.password")
        return (
          <Step key={read.label} n={i + 2} title={title}>
            <CodeLine
              text={read.command}
              actions={<CopyButton value={read.command} of={title} />}
            />
          </Step>
        )
      })}
      <Step n={reads.length + 2} title={t("connection.pasteUri")}>
        {withoutPassword(database) ? (
          <CodeLine text={uri()} actions={<CopyButton value={uri()} of={t("db.uri")} />} />
        ) : (
          <SecretLine label={t("db.uri")} reveal={reveal} text={uri} />
        )}
      </Step>
    </FromComputer>
  )
}
