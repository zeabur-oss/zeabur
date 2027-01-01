import { useForm } from "@tanstack/react-form"
import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { clusterIssuersQuery } from "@/api/queries/settings"
import { projectGatewaysQuery } from "@/api/queries/networking"
import { FormField } from "@/components/form-field"
import { ReviewWord, useDraft } from "@/components/plan/draft"
import { Unusable } from "@/components/refused"
import { useT } from "@/i18n"
import { listItems, unreadError } from "@/lib/status"
import { canIssue } from "@/model/cluster-issuers"
import { offered, routeChoice } from "@/model/gateways"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Select } from "@zeabur-oss/design-system/components/select"

// RFC 1123 host names, with the leading wildcard label Ingress and HTTPRoute allow. A hint only:
// the plan checks the name again.
const hostname = /^(\*\.)?([a-z0-9]([-a-z0-9]*[a-z0-9])?\.)*[a-z0-9]([-a-z0-9]*[a-z0-9])?$/
const isHost = (text: string) => {
  const host = text.trim().toLowerCase()
  return host.length > 0 && host.length <= 253 && hostname.test(host)
}

/** Asks for a domain: a new one with `choices`, or another name for the one in `value`. */
export function HostDialog({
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
  onReview: (host: string, route: Schemas.DomainRoute) => void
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
  const valid = (host: string) =>
    isHost(host) && (!gateway || offered(gateways, host.trim().toLowerCase()).includes(gateway))
  const form = useForm({
    defaultValues: { host: value },
    onSubmit: ({ value: { host } }) => {
      if (valid(host)) onReview(host.trim().toLowerCase(), routeChoice(gateway, issuer))
    },
  })
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onCancel())}>
      <DialogContent>
        <form
          className="contents"
          onSubmit={(event) => {
            event.preventDefault()
            void form.handleSubmit()
          }}
        >
          <DialogHeader closeLabel={t("common.close")}>
            <DialogTitle>{choices ? t("net.addDomain") : t("net.menu.edit")}</DialogTitle>
            {choices ? <DialogDescription>{t("net.addDomainBody")}</DialogDescription> : null}
          </DialogHeader>
          <DialogBody>
            <div className="flex flex-col gap-4">
              <div className="flex flex-col gap-2">
                <form.Field name="host">
                  {(f) => (
                    <FormField label={t("net.domain")}>
                      <Input
                        mono
                        placeholder="app.example.com"
                        value={f.state.value}
                        // oxlint-disable-next-line jsx-a11y/no-autofocus -- the dialog opens to type a name
                        autoFocus
                        onFocus={(event) => event.currentTarget.select()}
                        onChange={(event) => f.handleChange(event.target.value)}
                        onBlur={f.handleBlur}
                      />
                    </FormField>
                  )}
                </form.Field>
                <form.Subscribe selector={(s) => s.values.host.trim().toLowerCase()}>
                  {(host) =>
                    !isHost(host) ? (
                      <p className="type-meta text-secondary">{t("net.wholeDomain")}</p>
                    ) : hint && !host.includes("*") ? (
                      hint(host)
                    ) : null
                  }
                </form.Subscribe>
              </div>
              {choices ? (
                <form.Subscribe selector={(s) => s.values.host.trim().toLowerCase()}>
                  {(host) => {
                    const listeners = offered(gateways, host)
                    return (
                      <>
                        {unread ? <Unusable errors={[unread]} /> : null}
                        <GatewayChoice
                          listeners={listeners}
                          value={gateway}
                          onChange={setGateway}
                        />
                        {gateway ? null : (
                          <IssuerChoice host={host} value={issuer} onChange={setIssuer} />
                        )}
                      </>
                    )
                  }}
                </form.Subscribe>
              ) : null}
              {choices && drafting ? (
                <p className="type-meta text-secondary">{t("net.addDomainLater")}</p>
              ) : null}
            </div>
          </DialogBody>
          <DialogFooter>
            <Button type="button" variant="ghost" size="sm" onClick={onCancel}>
              {t("edit.cancel")}
            </Button>
            <form.Subscribe selector={(s) => valid(s.values.host)}>
              {(canSubmit) => (
                <Button type="submit" size="sm" disabled={!canSubmit}>
                  <ReviewWord />
                </Button>
              )}
            </form.Subscribe>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** Keep the chosen listener visible even when the host changes. */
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
  if (!value && listeners.length === 0) return null
  const mismatch = !!value && !listeners.includes(value)
  const items = (mismatch ? [value, ...listeners] : listeners).map((l) => {
    const [namespace, name, listener] = l.split("/")
    return { value: l, label: t("net.viaGateway", `${namespace}/${name}`, listener ?? "") }
  })
  return (
    <div className="flex flex-col gap-2">
      <FormField label={t("net.routeKind")} errors={mismatch ? [t("net.gatewayMismatch")] : []}>
        <Select
          value={value}
          aria-invalid={mismatch}
          onValueChange={(next) => onChange(String(next))}
          items={[{ value: "", label: t("net.viaIngress") }, ...items]}
        />
      </FormField>
      {value && !mismatch ? (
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
    <div className="flex flex-col gap-2">
      <FormField label={t("domainCert.issuer")}>
        <Select
          value={value}
          onValueChange={(next) => onChange(String(next))}
          items={[
            { value: "", label: t("domainCert.defaultIssuer", data?.default ?? "—") },
            ...others.map((i) => ({ value: i.name, label: i.name })),
          ]}
        />
      </FormField>
      {chosen && !canIssue(chosen, host) ? (
        <span className="type-meta text-warn-strong">{t("domainCert.needsDns", chosen.name)}</span>
      ) : null}
    </div>
  )
}
