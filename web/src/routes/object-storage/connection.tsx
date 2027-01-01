// An object store's Connection tab: the services that use it, how to reach it, and the keys for
// other tools.
import { ConnectedServices, ConnectionDetails, FromComputer, Step } from "@/components/connection"
import { useT } from "@/i18n"
import { portForward } from "@/model/database-access"
import { connectable, type ObjectStorage } from "@/model/object-storage"
import { Credentials } from "@/routes/object-storage/credentials"
import { Keys } from "@/routes/object-storage/keys"

export function StoreConnection({ project, store }: { project: string; store: ObjectStorage }) {
  const t = useT()
  const { connection } = store
  const accessKey = store.accessKey?.id
  return (
    <div className="flex flex-col gap-5">
      {store.httpsOnly ? (
        <p className="type-body text-secondary">{t("bucketFiles.httpsOnlyConnection")}</p>
      ) : (
        <ConnectedServices project={project} database={connectable(store)} />
      )}
      {connection ? (
        <ConnectionDetails
          cluster={<Credentials project={project} connection={connection} accessKey={accessKey} />}
          computer={<Computer project={project} connection={connection} accessKey={accessKey} />}
        />
      ) : null}
      <Keys project={project} store={store} />
    </div>
  )
}

function Computer({
  project,
  connection,
  accessKey,
}: {
  project: string
  connection: NonNullable<ObjectStorage["connection"]>
  accessKey?: string | null
}) {
  const t = useT()
  const { forward, localPort } = portForward(project, connection)
  return (
    <FromComputer project={project} forward={forward}>
      <Step n={2} title={t("connection.fillS3")}>
        <div className="rounded-lg border border-main">
          <Credentials
            project={project}
            connection={connection}
            accessKey={accessKey}
            endpoint={`http://127.0.0.1:${localPort}`}
          />
        </div>
      </Step>
    </FromComputer>
  )
}
