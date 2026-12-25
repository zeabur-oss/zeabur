// What a restore or a domain move does, under the writes of its plan.
import WarningIcon from "~icons/ph/warning"

import type { Schemas } from "@/api/client"
import { useT } from "@/i18n"
import { reasonOf } from "@/lib/status"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"

type Copy = Schemas.RestoreCopy

/** Names in a bounded, wrapping list. */
function Names({ names }: { names: string[] }) {
  return (
    <ul
      className="flex max-h-32 flex-wrap gap-x-3 gap-y-1 overflow-y-auto type-meta type-mono"
      translate="no"
    >
      {names.map((name) => (
        <li key={name}>{name}</li>
      ))}
    </ul>
  )
}

function Listed({ text, names }: { text: string; names: string[] }) {
  if (names.length === 0) return null
  return (
    <div className="flex flex-col gap-1">
      <p>{text}</p>
      <Names names={names} />
    </div>
  )
}

/** What a restore plan does to the projects, under the writes; the lists come from the backup. */
export function CopyFacts({ copy }: { copy: Copy }) {
  const t = useT()
  const inventory = copy.inventory
  const routes = inventory?.routes ?? []
  const services = inventory?.services ?? []
  return (
    <div className="flex flex-col gap-3">
      {copy.sameName ? (
        <p>{t("clusterBackups.copy.sameName", copy.source)}</p>
      ) : (
        <>
          <p>{t("clusterBackups.copy.into", copy.source, copy.into)}</p>
          <p>{t("clusterBackups.copy.keep", copy.source)}</p>
        </>
      )}
      {inventory && routes.length === 0 ? null : (
        <p>
          {routes.length > 0
            ? t("clusterBackups.copy.domainsLast", t("common.list", routes))
            : t("clusterBackups.copy.domainsLastAny")}
        </p>
      )}
      {copy.sameName || !inventory ? null : (
        <>
          <Listed
            text={t("clusterBackups.copy.cronJobs", inventory.cronJobs.length)}
            names={inventory.cronJobs}
          />
          <Listed
            text={t("clusterBackups.copy.services", copy.source, copy.into, services[0] ?? "")}
            names={services}
          />
          <Listed text={t("clusterBackups.copy.secrets", copy.source)} names={inventory.secrets} />
        </>
      )}
      {copy.error ? (
        <p className="type-meta text-muted-foreground">
          {t("clusterBackups.copy.unread", reasonOf(copy.error))}
        </p>
      ) : null}
      {copy.sameName ? null : (
        <p className="type-meta text-muted-foreground">
          {t("clusterBackups.copy.webhooks", copy.source)}
        </p>
      )}
    </div>
  )
}

/** What a domain move does, under the writes. */
export function MoveFacts({
  plan,
  from,
  to,
}: {
  plan: Schemas.BackupsPlan
  from: string
  to: string
}) {
  const t = useT()
  const hosts = plan.hosts ?? []
  const managed = plan.managed ?? []
  return (
    <div className="flex flex-col gap-2">
      {hosts.length > 0 ? (
        <p>{t("clusterBackups.move.hosts", t("common.list", hosts), from, to)}</p>
      ) : null}
      {managed.length > 0 ? (
        <p className="type-meta text-muted-foreground">
          {t("clusterBackups.move.managed", t("common.list", managed))}
        </p>
      ) : null}
      <p className="type-meta text-muted-foreground">{t("clusterBackups.move.brief")}</p>
    </div>
  )
}

/** What bringing domains back from a backup does, or which project still serves them and the
 * move that frees them. */
export function AttachFacts({
  plan,
  to,
  onMove,
}: {
  plan: Schemas.BackupsPlan
  to: string
  onMove: (from: string) => void
}) {
  const t = useT()
  const held = plan.held ?? []
  const hosts = plan.hosts ?? []
  if (held.length === 0)
    return (
      <div className="flex flex-col gap-2">
        <p>{t("clusterBackups.attach.hosts", t("common.list", hosts), to)}</p>
        <p className="type-meta text-muted-foreground">{t("clusterBackups.attach.brief")}</p>
      </div>
    )
  const projects = [...new Set(held.map((h) => h.project))]
  return (
    <div className="flex flex-col gap-3">
      {projects.map((project) => (
        <Alert key={project} variant="warn" role="note">
          <WarningIcon aria-hidden="true" />
          <AlertDescription>
            <div className="flex flex-col items-start gap-2">
              <span>
                {t(
                  "clusterBackups.attach.held",
                  t(
                    "common.list",
                    held.filter((h) => h.project === project).map((h) => h.host),
                  ),
                  project,
                  to,
                )}
              </span>
              <Button size="xs" variant="outline" onClick={() => onMove(project)}>
                {t("clusterBackups.attach.move", project)}
              </Button>
            </div>
          </AlertDescription>
        </Alert>
      ))}
    </div>
  )
}
