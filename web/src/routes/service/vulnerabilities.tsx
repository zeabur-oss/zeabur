// What Trivy Operator found in the images a service runs: one line on Overview, and the list.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { serviceVulnerabilitiesQuery } from "@/api/queries"
import { Ago, More } from "@/components/bits"
import { Problem } from "@/components/problem"
import { Entry, Fact, FoldedRows, Section } from "@/components/section"
import { VulnerabilityCounts } from "@/components/vulnerability-counts"
import { useT } from "@/i18n"
import type { Service } from "@/model/service"
import { countsOf, severityHealth, severityIn } from "@/model/vulnerabilities"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"

type Found = Schemas.ServiceVulnerabilities

/** Nothing until a report of the service's images is there. */
export function VulnerabilityFact({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const { data } = useQuery(serviceVulnerabilitiesQuery(project, service.kind, service.name))
  if (!data) return null
  const clean = data.vulnerabilities.length + data.secrets.length + data.errors.length === 0
  if (clean && !data.scannedAt) return null
  return (
    <Fact
      label={t("vuln.row")}
      action={clean ? null : <More onClick={() => setOpen(true)}>{t("components.view")}</More>}
    >
      {clean ? <span>{t("vuln.none")}</span> : <Summary found={data} />}
      {open ? (
        <VulnerabilityDrawer name={service.name} found={data} onClose={() => setOpen(false)} />
      ) : null}
    </Fact>
  )
}

function Summary({ found: { vulnerabilities, secrets } }: { found: Found }) {
  const t = useT()
  if (vulnerabilities.length + secrets.length === 0) return <span>{t("vuln.partly")}</span>
  return (
    <span className="flex min-w-0 flex-wrap items-center gap-x-4">
      <VulnerabilityCounts counts={countsOf(vulnerabilities)} />
      {secrets.length > 0 ? <span>{t("vuln.secretCount", secrets.length)}</span> : null}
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
  const { vulnerabilities, secrets, errors, scannedAt } = found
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
