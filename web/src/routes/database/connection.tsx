// Everything a service or a person needs to connect to a database.
import { CopyButton } from "@/components/bits"
import { ConnectServices } from "@/components/connect"
import { InternetAccess } from "@/routes/store/internet-access"
import { FactValue, OverviewFact } from "@/components/overview-card"
import { Mono } from "@/components/reveal"
import { useT } from "@/i18n"
import { databaseAddress, type Database } from "@/model/databases"
import { storeTitle } from "@/model/rename"
import { Outside } from "@/routes/database/outside"
import { Group } from "@/routes/service/group"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"

export function ConnectionDrawer({
  project,
  database,
  username,
  uri,
  onClose,
}: {
  project: string
  database: Database
  /** Unset while only its Secret names it. */
  username?: string
  /** The connection string, with the password once the person asked for it; `at` replaces where
   * it connects to. */
  uri: (at?: { host: string; port: number; options?: string }) => string
  onClose: () => void
}) {
  const t = useT()
  const c = database.connection
  const inSecret = c.usernameKey ? t("db.inSecret", c.secretName) : undefined
  const name = c.database ?? undefined
  return (
    <Drawer
      open
      onOpenChange={(open) => (open ? undefined : onClose())}
      title={t("overview.connection")}
      closeLabel={t("common.close")}
    >
      <div className="flex flex-col gap-5">
        <Group id="db-connection" title={t("overview.inCluster")}>
          <dl className="divide-y divide-main">
            <Detail label={t("db.host")} value={c.host} />
            <Detail label={t("db.port")} value={String(c.port)} />
            <Detail label={t("db.username")} value={username} instead={inSecret} />
            <Detail
              label={t("db.database")}
              value={name}
              instead={database.engine === "mysql" ? t("db.noDatabase") : undefined}
            />
            <Detail label={t("db.uri")} value={uri()} />
          </dl>
        </Group>
        <Group id="db-services" title={t("db.connect")}>
          <div className="p-4">
            <ConnectServices project={project} database={database} />
          </div>
        </Group>
        <Outside project={project} database={database} />
        <InternetAccess
          project={project}
          root={databaseAddress(database)}
          title={storeTitle(database)}
          inside={c}
          internet={database.internet}
          secret="password"
          uri={{ label: t("db.uri"), of: (address, options) => uri({ ...address, options }) }}
        />
      </div>
    </Drawer>
  )
}

function Detail({
  label,
  value,
  instead,
}: {
  label: string
  value?: string
  /** Said while there is no value; without it the row is left out. */
  instead?: string
}) {
  if (!value && !instead) return null
  return (
    <OverviewFact label={label} wide>
      <FactValue>
        {value ? (
          <>
            <Mono text={value} />
            <CopyButton value={value} of={label} />
          </>
        ) : (
          <span className="text-secondary">{instead}</span>
        )}
      </FactValue>
    </OverviewFact>
  )
}
