import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { certificateDatesQuery } from "@/api/queries/networking"
import { clusterIssuersQuery } from "@/api/queries/settings"
import { FormField } from "@/components/form-field"
import { TextFile } from "@/components/text-file"
import { useI18n, useT } from "@/i18n"
import { formatDate } from "@/lib/format"
import { canIssue, certificateNow, pemProblems, type CertificateNow } from "@/model/cluster-issuers"
import {
  AlsoFor,
  DomainDrawer,
  otherHosts,
  type DomainDrawerProps,
} from "@/routes/service/domain-drawer"
import { Input } from "@zeabur-oss/design-system/components/input"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"
import { Select } from "@zeabur-oss/design-system/components/select"

type Source = "issuer" | "own"
type Issuer = Schemas.IssuerView
type Choice = ReturnType<typeof useChoice>

const startIssuer = (now: CertificateNow, fallback?: string | null) =>
  now.as === "issuer" ? now.issuer : (fallback ?? "")

function useChoice(route: Schemas.Route, host: string) {
  const now = certificateNow(route, host)
  const issuers = useQuery(clusterIssuersQuery).data
  const listed = issuers && !issuers.error ? issuers.issuers : []
  const [source, setSource] = useState<Source>(now.as === "secret" ? "own" : "issuer")
  const [picked, setIssuer] = useState<string>()
  const [certificate, setCertificate] = useState("")
  const [key, setKey] = useState("")
  const issuer = picked ?? startIssuer(now, issuers?.default ?? listed[0]?.name)
  return {
    now,
    listed,
    chosen: listed.find((i) => i.name === issuer),
    source,
    setSource,
    issuer,
    setIssuer,
    certificate,
    setCertificate,
    key,
    setKey,
  }
}

/** Ingress-shim names one issuer for all of an Ingress's domains, so one of them can't leave. */
const issuingOthers = (route: Schemas.Route, others: string[]) =>
  Boolean(route.issuer) && others.length > 0

/** What keeps the domain on its Ingress, which it leaves for an own certificate. */
function keptBy(
  route: Schemas.Route,
  host: string,
): "password" | "redirect" | "maintenance" | undefined {
  if (route.basicAuth) return "password"
  if (route.redirects?.some((r) => r.host === host)) return "redirect"
  if (route.maintenance?.includes(host)) return "maintenance"
  return undefined
}

const unchanged = (c: Choice) =>
  c.source === "issuer" && c.now.as === "issuer" && c.now.issuer === c.issuer

/** The certificate the plan asks for, once the form has one. */
function sourceOf(
  c: Choice,
  host: string,
  blocked: boolean,
): Schemas.CertificateSource | undefined {
  if (c.source === "own") {
    const ok = !blocked && pemProblems(c.certificate, c.key).length === 0
    return ok ? { type: "own", certificate: c.certificate, key: c.key } : undefined
  }
  const name = c.issuer.trim()
  const fits = c.chosen === undefined || canIssue(c.chosen, host)
  return name && fits && !unchanged(c) ? { type: "issuer", name } : undefined
}

/** Where one domain of an Ingress gets its certificate: an issuer, or the person's own. */
export default function DomainCertificateDrawer(props: DomainDrawerProps) {
  const { project, service, route, host = "", plan, onClose } = props
  const t = useT()
  const choice = useChoice(route, host)
  const [tried, setTried] = useState(false)
  const others = otherHosts(props)
  const review = () => {
    setTried(true)
    const blocked = issuingOthers(route, others) && keptBy(route, host) !== undefined
    const certificate = sourceOf(choice, host, blocked)
    if (!certificate) return
    plan({
      title: t("domainCert.planTitle", host),
      service: { kind: service.kind, name: service.name },
      changes: [
        {
          op: "certificate",
          route: { kind: "Ingress", name: route.name },
          hostname: host,
          certificate,
        },
      ],
    })
    onClose()
  }
  return (
    <DomainDrawer
      title={t("domainPage.certificate")}
      note={tried && unchanged(choice) ? t("domainCert.nothing") : undefined}
      onReview={review}
      onClose={onClose}
    >
      <RadioGroup
        aria-label={t("domainPage.certificate")}
        value={choice.source}
        onValueChange={(value) => choice.setSource(value as Source)}
      >
        <RadioOption
          value="issuer"
          label={t("domainCert.fromIssuer")}
          description={
            choice.issuer ? t("domainCert.byIssuer", choice.issuer) : t("domainCert.renewed")
          }
        />
        <RadioOption
          value="own"
          label={t("domainCert.fromOwn")}
          description={t("domainCert.replaceYourself")}
        />
      </RadioGroup>
      {choice.source === "issuer" ? (
        <>
          <IssuerField choice={choice} host={host} />
          <AlsoFor hosts={others} />
        </>
      ) : (
        <>
          <OwnExpiry project={project} now={choice.now} />
          <OwnFields choice={choice} tried={tried} route={route} host={host} others={others} />
        </>
      )}
    </DomainDrawer>
  )
}

/** Which issuer: a choice only when the cluster has several, and a name to type when its issuers
 * cannot be read. */
function IssuerField({ choice, host }: { choice: Choice; host: string }) {
  const t = useT()
  const wrong: Issuer | undefined =
    choice.chosen && !canIssue(choice.chosen, host) ? choice.chosen : undefined
  const errors = wrong ? [t("domainCert.needsDns", wrong.name)] : []
  if (choice.listed.length === 1 && choice.chosen)
    return errors.map((error) => (
      <p key={error} role="alert" className="type-meta text-fail-strong">
        {error}
      </p>
    ))
  return (
    <FormField label={t("domainCert.issuer")} errors={errors}>
      {choice.listed.length > 0 ? (
        <Select
          size="sm"
          className="w-full"
          value={choice.issuer}
          onValueChange={(value) => choice.setIssuer(String(value))}
          items={choice.listed.map((i) => ({ value: i.name, label: i.name }))}
        />
      ) : (
        <Input
          size="sm"
          mono
          value={choice.issuer}
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => choice.setIssuer(event.target.value)}
        />
      )}
    </FormField>
  )
}

function OwnFields({
  choice,
  tried,
  route,
  host,
  others,
}: {
  choice: Choice
  tried: boolean
  route: Schemas.Route
  host: string
  others: string[]
}) {
  const t = useT()
  const problems = tried ? pemProblems(choice.certificate, choice.key) : []
  const moves = issuingOthers(route, others)
  const kept = moves ? keptBy(route, host) : undefined
  if (kept) {
    return (
      <p className="type-body text-warn-strong">
        {t(
          "domainCert.ownKept",
          route.name,
          t("common.list", others),
          t(`domainCert.keptBy.${kept}`, host),
        )}
      </p>
    )
  }
  return (
    <>
      {moves ? (
        <p className="type-body text-secondary">
          {t("domainCert.ownMoves", route.name, t("common.list", others))}
        </p>
      ) : null}
      <TextFile
        label={t("domainCert.certificate")}
        hint={t("domainCert.certificateHint")}
        upload={t("domainCert.upload")}
        rows={5}
        accept=".pem,.crt,.cer"
        placeholder="-----BEGIN CERTIFICATE-----"
        value={choice.certificate}
        onChange={choice.setCertificate}
        errors={problems.includes("certificate") ? [t("domainCert.badCert")] : []}
      />
      <TextFile
        label={t("domainCert.key")}
        hint={t("domainCert.keyHint")}
        upload={t("domainCert.upload")}
        rows={5}
        accept=".pem,.key"
        placeholder="-----BEGIN PRIVATE KEY-----"
        value={choice.key}
        onChange={choice.setKey}
        errors={problems.includes("key") ? [t("domainCert.badKey")] : []}
      />
    </>
  )
}

/** Until when the certificate in use is valid, when the person replaces it themself. */
function OwnExpiry({ project, now }: { project: string; now: CertificateNow }) {
  const t = useT()
  const { locale } = useI18n()
  const secret = now.as === "secret" ? now.secret : undefined
  const dates = useQuery({
    ...certificateDatesQuery(project, secret ?? ""),
    enabled: secret !== undefined,
  })
  if (!dates.data) return null
  return (
    <p className="type-body text-secondary" role="status">
      {t("domainCert.expires", formatDate(dates.data.notAfter, locale))}
    </p>
  )
}
