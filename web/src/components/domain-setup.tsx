import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"
import CaretRightIcon from "~icons/ph/caret-right"
import CheckIcon from "~icons/ph/check"
import CopyIcon from "~icons/ph/copy"

import type { Schemas } from "@/api/client"
import { CopyField } from "@/components/copy-field"
import { StatusDot } from "@/components/status"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { useI18n, useT, type Translate } from "@/i18n"
import { useCopied } from "@/lib/copy"
import { formatDate } from "@/lib/format"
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

/** Whether a domain is set up, as a dot and its words. */
export function useDomainWords() {
  const t = useT()
  return ({ setup, dns }: DomainCheck) => {
    if (setup === "invalid" && dns === "missing")
      return { health: severity.dnsMissing, text: t("domain.noRecord") }
    const text = setup === "invalid" ? t("domain.cert.failed") : t(`domain.${setup}`)
    return { health: configHealth[setup], text }
  }
}

/** One line beside a domain: whether it is set up, and its certificate. */
export function DomainState({ check }: { check: DomainCheck }) {
  const { health, text } = useDomainWords()(check)
  return (
    <span className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-sm text-secondary">
      <span className="flex items-center gap-1.5" role="status">
        <StatusDot health={health} />
        {text}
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
    <span className="ml-3 text-tertiary">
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
  // Without a record there is nothing to issue for yet, and the record is what to fix.
  const issuing = certificate?.health === "progress" && check.dns !== "missing"
  const troubled = certificate?.health === "fail" || issuing
  const wrongName = check.readAsAddress && check.dns === "elsewhere"
  if (!wrongName && !troubled) return null
  return (
    <div className="flex flex-col gap-3 px-4 pb-4 text-xs sm:pl-9">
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
  checked,
  checking,
  onCheck,
}: {
  id: string
  host: string
  check: DomainCheck
  suffixes?: readonly string[]
  /** The person asked for a check, and it answered. */
  checked: boolean
  checking: boolean
  onCheck: () => void
}) {
  const t = useT()
  const dns = dnsSetup(host, check, suffixes)
  if (dns.as === "name") return null
  const { title, hint } = dnsStep(t, dns, host, wildcardFor(host, suffixes))
  return (
    <div
      id={id}
      role="group"
      aria-label={t("domain.dnsOf", host)}
      className="divide-y divide-main overflow-hidden rounded-lg border border-main"
    >
      <div className="flex flex-col gap-1 px-4 py-3">
        <p className="text-sm font-medium text-main">{title}</p>
        {hint ? <p className="text-xs text-secondary">{hint}</p> : null}
      </div>
      {dns.records.map((record) => (
        <RecordCells
          key={`${record.type}/${record.value}`}
          record={record}
          was={dns.as === "elsewhere" ? dns.resolved : undefined}
        />
      ))}
      <div className="flex flex-wrap items-center justify-between gap-3 bg-muted px-4 py-2.5">
        <p
          role="status"
          className="flex min-w-0 flex-1 basis-48 items-center gap-2 text-xs text-secondary"
        >
          <StatusDot health={checking ? "idle" : foundHealth[dns.as]} />
          {checking
            ? t("domain.checking")
            : checked && dns.as === "missing"
              ? t("domain.result.stillMissing")
              : dnsResult(t, dns)}
        </p>
        <Button size="sm" variant="secondary" disabled={checking} onClick={onCheck}>
          {t("domain.checkAgain")}
        </Button>
      </div>
    </div>
  )
}

/** One record, a cell for each value; the name and the value are copied by their whole cell. */
function RecordCells({ record, was }: { record: DnsRecord; was?: string[] }) {
  const t = useT()
  return (
    <dl className="grid divide-y divide-main sm:grid-cols-dns-record sm:divide-x sm:divide-y-0">
      <div className="flex gap-3 px-4 py-3 sm:flex-col sm:gap-1">
        <dt className={cellLabel}>{t("domain.record.type")}</dt>
        <dd className="type-mono leading-5 text-main" translate="no">
          {record.type}
        </dd>
      </div>
      <CopyCell label={t("domain.record.name")} value={record.name} />
      <CopyCell label={t("domain.record.value")} value={record.value} was={was} />
    </dl>
  )
}

const cellLabel = "w-10 shrink-0 text-xs leading-5 text-secondary sm:w-auto"

function CopyCell({ label, value, was }: { label: string; value: string; was?: string[] }) {
  const t = useT()
  const { copied, copy } = useCopied()
  return (
    <div className="group relative flex min-w-0 items-start gap-3 px-4 py-3 transition-colors hover:bg-v2-surface-hover">
      <div className="flex min-w-0 flex-1 gap-3 sm:flex-col sm:gap-1">
        <dt className={cellLabel}>{label}</dt>
        <dd className="min-w-0 leading-5 wrap-anywhere">
          <span className="type-mono text-main" translate="no">
            {value}
          </span>
          {was?.length ? (
            <span className="block text-xs text-secondary">
              {t("domain.record.now", t("common.list", was))}
            </span>
          ) : null}
        </dd>
      </div>
      <button
        type="button"
        aria-label={t("domain.record.copy", label)}
        className="flex shrink-0 items-center gap-1 self-center text-xs text-secondary group-hover:text-main after:absolute after:inset-0"
        onClick={() => void copy(value)}
      >
        {copied ? (
          <>
            <CheckIcon aria-hidden="true" className="size-4 text-ok" />
            <span role="status">{t("common.copied")}</span>
          </>
        ) : (
          <CopyIcon aria-hidden="true" className="size-4" />
        )}
      </button>
    </div>
  )
}

type DnsRecords = Exclude<DnsSetup, { as: "name" }>

const foundHealth = {
  found: "ok",
  missing: severity.dnsMissing,
  elsewhere: severity.dnsElsewhere,
  unknown: "idle",
} as const

function dnsStep(
  t: Translate,
  dns: DnsRecords,
  host: string,
  wildcard: string | undefined,
): { title: string; hint?: string } {
  if (dns.records.length === 0) return { title: t("domain.askAdmin") }
  if (dns.as === "elsewhere")
    return { title: stepTitle(t, dns, wildcard), hint: t("domain.step.proxied") }
  // A provider that adds the domain itself wants only the part before it.
  const below = dns.as === "missing" && !wildcard && host.split(".").length > 2
  return {
    title: stepTitle(t, dns, wildcard),
    hint: below ? t("domain.step.name") : undefined,
  }
}

const steps = {
  found: "domain.step.found",
  missing: "domain.step.add",
  elsewhere: "domain.step.change",
  unknown: "domain.step.needs",
} as const

function stepTitle(t: Translate, { as, records }: DnsRecords, wildcard: string | undefined) {
  if (wildcard && as !== "found") return t("domain.step.wildcard", wildcard)
  return t(steps[as], records.length)
}

function dnsResult(t: Translate, dns: DnsRecords): string {
  switch (dns.as) {
    case "found":
      return t("domain.result.found")
    case "missing":
      return t("domain.result.missing")
    case "elsewhere":
      return dns.records.length > 0
        ? t("domain.result.notYet")
        : t("domain.result.elsewhere", t("common.list", dns.resolved))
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
  if (isSslip(host)) return <p className="type-meta text-secondary">{t("domain.noDns")}</p>
  const wildcard = wildcardFor(host, suffixes)
  if (wildcard) return <p className="type-meta text-secondary">{t("domain.wildcard", wildcard)}</p>
  const known = recordsFor(host, given).length > 0
  return (
    <p className="type-meta text-secondary">
      {known ? t("domain.afterAdding") : t("domain.askAdmin")}
    </p>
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
