// What Trivy Operator found in the images a service runs: one line on Overview, and the list.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import { isUnread, type Schemas } from "@/api/client"
import { serviceVulnerabilitiesQuery } from "@/api/queries"
import { Ago } from "@/components/bits"
import { FactValue, LineButton, OverviewFact } from "@/components/overview-card"
import { Problem } from "@/components/problem"
import { Entry, FoldedRows, Section } from "@/components/section"
import { VulnerabilityCounts } from "@/components/vulnerability-counts"
import { useT } from "@/i18n"
import type { Service } from "@/model/service"
import { countsOf, missedIn, severityHealth, severityIn } from "@/model/vulnerabilities"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"

type Found = Schemas.ServiceVulnerabilities

/** Nothing while the component that scans images is not installed. */
export function VulnerabilityFact({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const query = useQuery(serviceVulnerabilitiesQuery(project, service.kind, service.name))
  if (isUnread(query))
    return (
      <OverviewFact label={t("vuln.row")}>
        <FactValue>{t("vuln.unread")}</FactValue>
      </OverviewFact>
    )
  const { data } = query
  if (!data) return null
  if (data.error?.code === 404) return null
  const clean = data.vulnerabilities.length + data.secrets.length + data.errors.length === 0
  return (
    <OverviewFact label={t("vuln.row")}>
      {clean ? (
        <FactValue>
          {missedIn(data) ? <Missed found={data} /> : <span>{t("vuln.none")}</span>}
        </FactValue>
      ) : (
        <LineButton onClick={() => setOpen(true)}>
          <Summary found={data} />
        </LineButton>
      )}
      {open ? (
        <VulnerabilityDrawer name={service.name} found={data} onClose={() => setOpen(false)} />
      ) : null}
    </OverviewFact>
  )
}

function Summary({ found }: { found: Found }) {
  const { vulnerabilities, secrets } = found
  return (
    <span className="flex min-w-0 flex-col">
      <VulnerabilityCounts
        vulnerabilities={countsOf(vulnerabilities)}
        secrets={countsOf(secrets)}
      />
      <Missed found={found} />
    </span>
  )
}

/** What was not checked, in one line. */
function Missed({ found }: { found: Found }) {
  const t = useT()
  const missed = missedIn(found)
  if (!missed) return null
  return (
    <span className="min-w-0 break-words text-secondary">
      {missed === "unscanned"
        ? t("vuln.unscanned", t("common.list", found.unscanned))
        : t(`vuln.${missed}`)}
    </span>
  )
}

function VulnerabilityDrawer({
  name,
  found,
  onClose,
}: {
  name: string
  found: Found
  onClose: () => void
}) {
  const t = useT()
  const { vulnerabilities, secrets, errors, scannedAt, unscanned } = found
  const containers = new Set([...vulnerabilities, ...secrets].map((finding) => finding.container))
  const several = containers.size > 1
  return (
    <Drawer
      open
      onOpenChange={(open) => (open ? undefined : onClose())}
      size="md"
      title={t("vuln.title", name)}
      description={t("vuln.lead")}
      closeLabel={t("common.close")}
    >
      <div className="flex flex-col gap-6">
        {scannedAt ? (
          <p className="type-meta text-secondary">
            {t("vuln.scanned")} <Ago iso={scannedAt} />
          </p>
        ) : null}
        {unscanned.length > 0 ? (
          <p className="type-body text-secondary">
            {t("vuln.unscanned", t("common.list", unscanned))}
          </p>
        ) : null}
        {errors.map((error) => (
          <Problem key={error.message} error={error} />
        ))}
        {secrets.length > 0 ? <Secrets secrets={secrets} several={several} /> : null}
        {vulnerabilities.length > 0 ? (
          <Vulnerabilities vulnerabilities={vulnerabilities} several={several} />
        ) : null}
      </div>
    </Drawer>
  )
}

/** `several`: the service runs more than one container with a finding, so each row names its own. */
function Secrets({ secrets, several }: { secrets: Schemas.TrivySecret[]; several: boolean }) {
  const t = useT()
  return (
    <Section id="exposed-secrets" title={t("vuln.secrets")} description={t("vuln.secretsNext")}>
      <FoldedRows items={secrets} limit={5} keyOf={(s) => `${s.container}/${s.file}/${s.title}`}>
        {(secret) => (
          <Entry health={severityHealth[severityIn(secret)]} title={secret.title}>
            <p className="type-mono break-all text-secondary" translate="no">
              {secret.file}
            </p>
            {several ? <Container name={secret.container} /> : null}
          </Entry>
        )}
      </FoldedRows>
    </Section>
  )
}

function Vulnerabilities({
  vulnerabilities,
  several,
}: {
  vulnerabilities: Schemas.TrivyVulnerability[]
  several: boolean
}) {
  const t = useT()
  return (
    <Section id="vulnerabilities" title={t("vuln.label")} count={vulnerabilities.length}>
      <FoldedRows
        items={vulnerabilities}
        limit={20}
        keyOf={(v) => `${v.container}/${v.id}/${v.package}/${v.installedVersion}`}
      >
        {(found) => (
          <Entry
            health={severityHealth[severityIn(found)]}
            title={<span translate="no">{found.package}</span>}
          >
            <p className="text-secondary">
              {t(`vuln.severity.${severityIn(found)}`)}
              {t("common.sep")}
              <Advisory found={found} />
            </p>
            <p className="text-secondary">
              {found.fixedVersion
                ? t("vuln.fixed", found.installedVersion, found.fixedVersion)
                : t("vuln.unfixed", found.installedVersion)}
            </p>
            <p className="break-words text-secondary" lang="en" translate="no">
              {found.title}
            </p>
            {several ? <Container name={found.container} /> : null}
          </Entry>
        )}
      </FoldedRows>
    </Section>
  )
}

function Advisory({ found: { id, link } }: { found: Schemas.TrivyVulnerability }) {
  const t = useT()
  if (!link) return <span translate="no">{id}</span>
  return (
    <a
      href={link}
      target="_blank"
      rel="noreferrer noopener"
      className="underline underline-offset-4 hover:text-main"
      translate="no"
    >
      {id}
      <span className="sr-only">{t("settings.opensInNewTab")}</span>
    </a>
  )
}

function Container({ name }: { name: string }) {
  const t = useT()
  return <p className="type-meta text-secondary">{t("vuln.container", name)}</p>
}
