import { useForm } from "@tanstack/react-form"
import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { clusterIssuersQuery, projectGatewaysQuery } from "@/api/queries"
import { FormField } from "@/components/form-field"
import { ReviewWord, useDraft } from "@/components/plan/draft"
import { Unusable } from "@/components/refused"
import { useT } from "@/i18n"
import { listItems, unreadError } from "@/lib/status"
import { canIssue } from "@/model/cluster-issuers"
import { offered, parentOf } from "@/model/gateways"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Select } from "@zeabur-oss/design-system/components/select"

// RFC 1123 host names, with the leading wildcard label Ingress and HTTPRoute allow. A hint only:
// the plan checks the name again.
const hostname = /^(\*\.)?([a-z0-9]([-a-z0-9]*[a-z0-9])?\.)*[a-z0-9]([-a-z0-9]*[a-z0-9])?$/
const isHost = (text: string) => {
  const host = text.trim().toLowerCase()
  return host.length > 0 && host.length <= 253 && hostname.test(host)
}

export type Choice = Pick<Schemas.AddDomainChange, "certificate" | "parent">

export function HostForm({
  value,
  hint,
  choices,
  onCancel,
  onReview,
}: {
  value: string
  /** What the typed host will need, once it is a host name. */
  hint?: (host: string) => ReactNode
  /** The project whose Gateways and the cluster's issuers to offer, for a new domain. */
  choices?: string
  onCancel: () => void
  onReview: (host: string, choice: Choice) => void
}) {
  const t = useT()
  const drafting = useDraft() !== null
  const [issuer, setIssuer] = useState("")
  const [gateway, setGateway] = useState("")
  const read = useQuery({
    ...projectGatewaysQuery(choices ?? ""),
    enabled: choices !== undefined,
  }).data?.gateways
  const gateways = listItems(read) ?? []
  const unread = unreadError(read)
  const form = useForm({
    defaultValues: { host: value },
    onSubmit: ({ value: { host } }) => {
      if (!isHost(host)) return
      const name = host.trim().toLowerCase()
      const parent = offered(gateways, name).includes(gateway) ? parentOf(gateway) : undefined
      onReview(name, parent ? { parent } : issuerChoice(issuer))
    },
  })
  return (
    <form
      className="flex flex-wrap items-center gap-2"
      onSubmit={(event) => {
        event.preventDefault()
        void form.handleSubmit()
      }}
    >
      <form.Field name="host">
        {(f) => (
          <FormField label={t("net.domain")} hideLabel className="sm:w-72">
            <Input
              size="sm"
              mono
              placeholder="app.example.com"
              value={f.state.value}
              // oxlint-disable-next-line jsx-a11y/no-autofocus -- the field opens on request, to be typed in
              autoFocus
              onFocus={(event) => event.currentTarget.select()}
              onChange={(event) => f.handleChange(event.target.value)}
              onBlur={f.handleBlur}
            />
          </FormField>
        )}
      </form.Field>
      <Button type="button" variant="ghost" size="xs" onClick={onCancel}>
        {t("edit.cancel")}
      </Button>
      <form.Subscribe selector={(s) => isHost(s.values.host)}>
        {(valid) => (
          <Button type="submit" size="xs" disabled={!valid}>
            <ReviewWord />
          </Button>
        )}
      </form.Subscribe>
      {hint ? (
        <form.Subscribe selector={(s) => s.values.host.trim().toLowerCase()}>
          {(host) =>
            isHost(host) && !host.includes("*") ? <div className="w-full">{hint(host)}</div> : null
          }
        </form.Subscribe>
      ) : null}
      {choices ? (
        <form.Subscribe selector={(s) => s.values.host.trim().toLowerCase()}>
          {(host) => {
            const listeners = offered(gateways, host)
            const chosen = listeners.includes(gateway) ? gateway : ""
            return (
              <>
                {unread ? <Unusable errors={[unread]} /> : null}
                <GatewayChoice listeners={listeners} value={chosen} onChange={setGateway} />
                {chosen ? null : <IssuerChoice host={host} value={issuer} onChange={setIssuer} />}
              </>
            )
          }}
        </form.Subscribe>
      ) : null}
      {choices && drafting ? (
        <p className="w-full type-meta text-muted-foreground">{t("net.addDomainLater")}</p>
      ) : null}
    </form>
  )
}

const issuerChoice = (issuer: string): Pick<Choice, "certificate"> =>
  issuer ? { certificate: { type: "issuer", name: issuer } } : {}

/** Ingress, or one of `listeners`. Shown only when there is one. */
function GatewayChoice({
  listeners,
  value,
  onChange,
}: {
  listeners: string[]
  value: string
  onChange: (gateway: string) => void
}) {
  const t = useT()
  if (listeners.length === 0) return null
  const items = listeners.map((l) => {
    const [namespace, name, listener] = l.split("/")
    return { value: l, label: t("net.viaGateway", `${namespace}/${name}`, listener ?? "") }
  })
  return (
    <div className="flex w-full flex-wrap items-center gap-2">
      <span className="type-meta w-12 shrink-0 text-muted-foreground">{t("net.routeKind")}</span>
      <Select
        size="sm"
        className="sm:w-72"
        value={value}
        onValueChange={(next) => onChange(String(next))}
        items={[{ value: "", label: t("net.viaIngress") }, ...items]}
      />
      {value ? (
        <span className="type-meta text-muted-foreground">{t("net.gatewayHttps")}</span>
      ) : null}
    </div>
  )
}

/** The issuer of a new domain: the default one, or another the person may read. Shown only when
 * there is a choice; a wildcard host needs a DNS-01 issuer. */
function IssuerChoice({
  host,
  value,
  onChange,
}: {
  host: string
  value: string
  onChange: (issuer: string) => void
}) {
  const t = useT()
  const data = useQuery(clusterIssuersQuery).data
  const issuers = data && !data.error ? data.issuers : []
  const others = issuers.filter((i) => i.name !== data?.default)
  if (others.length === 0) return null
  const chosen = issuers.find((i) => i.name === (value || data?.default))
  return (
    <div className="flex w-full flex-wrap items-center gap-2">
      <span className="type-meta w-12 shrink-0 text-muted-foreground">
        {t("domainCert.issuer")}
      </span>
      <Select
        size="sm"
        className="sm:w-72"
        value={value}
        onValueChange={(next) => onChange(String(next))}
        items={[
          { value: "", label: t("domainCert.defaultIssuer", data?.default ?? "—") },
          ...others.map((i) => ({ value: i.name, label: i.name })),
        ]}
      />
      {chosen && !canIssue(chosen, host) ? (
        <span className="type-meta text-warn-strong">{t("domainCert.needsDns", chosen.name)}</span>
      ) : null}
    </div>
  )
}
