import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { CopyField } from "@/components/copy-field"
import { StatusDot } from "@/components/status"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { useI18n, useT, type Translate } from "@/i18n"
import { formatAgo, formatDate } from "@/lib/format"
import { cn } from "@/lib/utils"
import {
  dnsSetup,
  isSslip,
  recordsFor,
  wildcardFor,
  type DnsRecord,
  type DnsSetup,
} from "@/model/domains"
import { Button } from "@zeabur-oss/design-system/components/button"
import { severity } from "@/model/severity"

type DomainCheck = Schemas.DomainCheck

const configHealth = {
  valid: "ok",
  invalid: severity.unreachable,
  pending: severity.issuingCertificate,
  elsewhere: severity.dnsElsewhere,
  unknown: "idle",
} as const

function stateWords(t: Translate, check: DomainCheck): string {
  if (check.setup !== "invalid") return t(`domain.${check.setup}`)
  return check.dns === "missing" ? t("domain.noRecord") : t("domain.cert.failed")
}

/** One line beside a domain: whether it is set up, and its certificate. */
export function DomainState({
  check,
  size = "type-meta",
}: {
  check: DomainCheck
  size?: "type-meta" | "text-sm"
}) {
  const t = useT()
  return (
    <span className={cn("flex flex-wrap items-center gap-x-2 gap-y-0.5 text-secondary", size)}>
      <span className="flex items-center gap-1.5" role="status">
        <StatusDot health={configHealth[check.setup]} />
        <span className={check.setup === "invalid" ? "text-fail-strong" : undefined}>
          {stateWords(t, check)}
        </span>
      </span>
      <CertificateNote certificate={check.certificate} />
    </span>
  )
}

/** Until when an issued certificate is valid; nothing for any other. */
export function CertificateNote({ certificate }: { certificate: DomainCheck["certificate"] }) {
  const t = useT()
  const { locale } = useI18n()
  if (certificate?.health !== "ok") return null
  return (
    <span className="text-tertiary">
      {certificate.notAfter
        ? t("domain.cert.until", formatDate(certificate.notAfter, locale))
        : t("domain.cert.ready")}
    </span>
  )
}

/** What is wrong with a domain besides its DNS record: a name that carries a wrong address, or
 * its certificate, in cert-manager's words. */
export function DomainTrouble({ check }: { check: DomainCheck }) {
  const t = useT()
  const certificate = check.certificate
  const troubled = certificate?.health === "fail" || certificate?.health === "progress"
  const wrongName = check.readAsAddress && check.dns === "elsewhere"
  if (!wrongName && !troubled) return null
  return (
    <div className="flex flex-col gap-3 text-sm">
      {wrongName ? (
        <p className="text-secondary">
          {t("domain.sslipName", t("common.list", check.resolved ?? []))}
        </p>
      ) : null}
      {certificate && troubled ? (
        <CertificateTrouble certificate={certificate} shared={check.shared} />
      ) : null}
    </div>
  )
}

function CertificateTrouble({
  certificate,
  shared,
}: {
  certificate: NonNullable<DomainCheck["certificate"]>
  shared?: boolean
}) {
  const t = useT()
  const failed = certificate.health === "fail"
  return (
    <div className="flex flex-col gap-1">
      <p className="flex flex-wrap items-center gap-1.5 font-medium">
        <StatusDot health={failed ? severity.certificateFailed : severity.issuingCertificate} />
        {failed ? t("domain.cert.failed") : t("domain.cert.issuing")}
        {failed ? (
          <span className="font-normal text-secondary">{t("domain.cert.retries")}</span>
        ) : null}
      </p>
      {certificate.rateLimited ? (
        <p className="text-secondary">
          {shared ? t("domain.cert.rateLimitedShared") : t("domain.cert.rateLimited")}
        </p>
      ) : null}
      {certificate.message ? (
        <Collapsible defaultOpen={failed}>
          <CollapsibleTrigger variant="disclosure">
            <CaretRightIcon aria-hidden="true" />
            {t("domain.cert.says")}
          </CollapsibleTrigger>
          <CollapsibleContent>
            <p className="pt-1 type-meta break-words text-secondary" lang="en" translate="no">
              {certificate.message}
            </p>
          </CollapsibleContent>
        </Collapsible>
      ) : null}
    </div>
  )
}

/** What to do at the DNS provider, the records to copy, and what the last check found. */
export function DnsBlock({
  id,
  host,
  check,
  suffixes,
  checkedAt,
  checking,
  onCheck,
}: {
  id: string
  host: string
  check: DomainCheck
  suffixes?: readonly string[]
  /** When the last answer came, in milliseconds. */
  checkedAt: number
  checking: boolean
  onCheck: () => void
}) {
  const t = useT()
  const { locale } = useI18n()
  const dns = dnsSetup(host, check, suffixes)
  if (dns.as === "name") return null
  const { title, hint } = dnsStep(t, dns, wildcardFor(host, suffixes))
  return (
    <div
      id={id}
      role="group"
      aria-label={t("domain.dnsOf", host)}
      className="overflow-hidden rounded-lg border border-v2-border"
    >
      <div className="flex flex-col gap-4 p-4">
        <div className="flex flex-col gap-1">
          <p className="text-sm font-medium text-main">{title}</p>
          {hint ? <p className="type-body text-secondary">{hint}</p> : null}
        </div>
        {dns.records.length > 0 ? <Records records={dns.records} /> : null}
      </div>
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 border-t border-v2-border bg-muted/30 px-4 py-2.5">
        <p
          role="status"
          className="flex min-w-0 flex-1 basis-60 items-start gap-2 type-body text-secondary"
        >
          <span className="flex h-5 shrink-0 items-center">
            <StatusDot health={checking ? "idle" : foundHealth[dns.as]} />
          </span>
          {checking ? (
            t("domain.checking")
          ) : (
            <span>
              {dnsResult(t, dns)}{" "}
              <span className="whitespace-nowrap text-tertiary">
                {t("domain.checkedAgo", formatAgo(new Date(checkedAt).toISOString(), locale))}
              </span>
            </span>
          )}
        </p>
        <CheckAgain checking={checking} onCheck={onCheck} />
      </div>
    </div>
  )
}

type DnsRecords = Exclude<DnsSetup, { as: "name" }>

const foundHealth = {
  found: "ok",
  missing: severity.unreachable,
  elsewhere: severity.dnsElsewhere,
  unknown: "idle",
} as const

function dnsStep(
  t: Translate,
  { as, records }: DnsRecords,
  wildcard: string | undefined,
): { title: string; hint?: string } {
  if (records.length === 0) return { title: t("domain.askAdmin") }
  if (as === "found") return { title: t("domain.step.found", records.length) }
  const hint = as === "elsewhere" ? t("domain.step.proxied") : undefined
  if (wildcard) return { title: t("domain.step.wildcard", wildcard), hint }
  if (as === "elsewhere") return { title: t("domain.step.change", records.length), hint }
  return { title: t(as === "missing" ? "domain.step.add" : "domain.step.needs", records.length) }
}

function dnsResult(t: Translate, dns: DnsRecords): string {
  switch (dns.as) {
    case "found":
      return t("domain.result.found")
    case "missing":
      return t("domain.result.missing")
    case "elsewhere":
      return t("domain.result.elsewhere", t("common.list", dns.resolved))
    case "unknown":
      return dns.resolved.length > 0
        ? t("domain.result.unclear", t("common.list", dns.resolved))
        : t("domain.dns.unknown")
  }
}

/** Looks the domain up again now instead of at the next poll. */
export function CheckAgain({ checking, onCheck }: { checking?: boolean; onCheck: () => void }) {
  const t = useT()
  return (
    <div>
      <Button size="xs" variant="outline" disabled={checking} onClick={onCheck}>
        <ArrowClockwiseIcon aria-hidden="true" data-icon="inline-start" />
        {checking ? t("domain.checking") : t("domain.checkAgain")}
      </Button>
    </div>
  )
}

/** Under the field that adds a domain: what its DNS will need. */
export function DnsHint({
  host,
  records: given,
  suffixes,
}: {
  host: string
  records: Schemas.DnsRecord[]
  suffixes?: readonly string[]
}) {
  const t = useT()
  if (isSslip(host)) return null
  const wildcard = wildcardFor(host, suffixes)
  if (wildcard) return <p className="type-meta text-secondary">{t("domain.wildcard", wildcard)}</p>
  const records = recordsFor(host, given)
  if (records.length === 0)
    return <p className="type-meta text-secondary">{t("domain.askAdmin")}</p>
  return (
    <div className="flex flex-col gap-2">
      <p className="type-meta text-secondary">{t("domain.afterAdding", host)}</p>
      <Records records={records} />
    </div>
  )
}

/** DNS records to copy into a provider's form, a field for each value. */
export function Records({ records }: { records: DnsRecord[] }) {
  const t = useT()
  return (
    <ul className="@container flex flex-col gap-4">
      {records.map((record) => (
        <li key={`${record.type}/${record.value}`}>
          <dl className="grid gap-x-3 gap-y-2 @xl:grid-cols-dns-record">
            <RecordField label={t("domain.record.type")} value={record.type} />
            <RecordField label={t("domain.record.name")} value={record.name} />
            <RecordField label={t("domain.record.value")} value={record.value} />
          </dl>
        </li>
      ))}
    </ul>
  )
}

function RecordField({ label, value }: { label: string; value: string }) {
  const t = useT()
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <dt className="type-meta text-secondary">{label}</dt>
      <dd translate="no">
        <CopyField value={value} label={t("domain.record.copy", label)} />
      </dd>
    </div>
  )
}
