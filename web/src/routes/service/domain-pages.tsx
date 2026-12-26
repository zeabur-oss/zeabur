import { useState } from "react"

import type { Schemas } from "@/api/client"
import { Segmented } from "@/components/bits"
import { FormField } from "@/components/form-field"
import { useT } from "@/i18n"
import { isGateway } from "@/model/domains"
import {
  ERROR_KEYS,
  pageChanges,
  sharedText,
  tooLarge,
  type PageKey,
  type Pages,
  type PageText,
} from "@/model/error-pages"
import {
  AlsoFor,
  DomainDrawer,
  otherHosts,
  routeRef,
  type DomainDrawerProps,
} from "@/routes/service/domain-drawer"
import { pageWith, usePages } from "@/routes/service/domain-reads"

import { Button } from "@zeabur-oss/design-system/components/button"
import { Card, CardBody } from "@zeabur-oss/design-system/components/card"
import { Input } from "@zeabur-oss/design-system/components/input"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

/** The two switches of a domain's pages, and the pages that were edited. */
function usePagesPlan(
  props: DomainDrawerProps,
  on: { is: "maintenance" | "errorPages"; next: boolean },
) {
  const { project, route, host = "" } = props
  const current = usePages(project)
  const [edited, setEdited] = useState<Partial<Pages>>({})
  const [tried, setTried] = useState(false)
  const was = {
    maintenance: route.maintenance?.includes(host) ?? false,
    errorPages: route.errorPages != null,
  }
  const changes: Schemas.Change[] = current.ready
    ? pageChanges(
        routeRef(route),
        host,
        { ...was, server: current.server, pages: current.stored, defaults: current.defaults },
        { ...was, [on.is]: on.next, edited },
      )
    : []
  const large = Object.values(edited).some(tooLarge)
  return { current, edited, setEdited, tried, setTried, changes, large }
}

/** Show visitors a page while the site is worked on. The button that opens the drawer starts or
 * ends it, so that choice is taken. */
export function MaintenanceDrawer(props: DomainDrawerProps) {
  const { route, host = "" } = props
  const t = useT()
  const [on, setOn] = useState(!route.maintenance?.includes(host))
  const plan = usePagesPlan(props, { is: "maintenance", next: on })
  const others = otherHosts(props)
  return (
    <PagesDrawer {...props} title={t("domainPage.maintenance")} form={plan}>
      <RadioGroup
        aria-label={t("domainPage.maintenance")}
        value={on ? "on" : "off"}
        onValueChange={(value) => setOn(value === "on")}
      >
        <RadioOption value="off" label={t("domainAccess.serve")} />
        <RadioOption
          value="on"
          label={t("domainPages.maintenance")}
          description={t("domainPages.maintenanceHint", props.service.name)}
        />
      </RadioGroup>
      <PageFields form={plan} keys={maintenanceKeys} />
      {on && isGateway(route) && others.length > 0 ? (
        <p className="type-meta text-secondary">
          {t("domainPages.gatewayMoves", t("common.list", others))}
        </p>
      ) : null}
    </PagesDrawer>
  )
}

const maintenanceKeys = ["maintenance"] as const

/** Show visitors a page when the service does not answer. */
export function ErrorPageDrawer(props: DomainDrawerProps) {
  const { route } = props
  const t = useT()
  const [on, setOn] = useState(true)
  const plan = usePagesPlan(props, { is: "errorPages", next: on })
  return (
    <PagesDrawer {...props} title={t("domainPage.errorPage")} form={plan}>
      {route.errorPages != null ? (
        <RadioGroup
          aria-label={t("domainPage.errorPage")}
          value={on ? "on" : "off"}
          onValueChange={(value) => setOn(value === "on")}
        >
          <RadioOption value="off" label={t("domainPages.codeOnly")} />
          <RadioOption value="on" label={t("domainPages.ownPage")} />
        </RadioGroup>
      ) : (
        <p className="type-body text-secondary">{t("domainPages.errorPagesHint")}</p>
      )}
      {on ? <PageFields form={plan} keys={ERROR_KEYS} /> : <AlsoFor hosts={otherHosts(props)} />}
    </PagesDrawer>
  )
}

type PagesPlan = ReturnType<typeof usePagesPlan>

function PagesDrawer({
  title,
  form,
  service,
  host = "",
  plan,
  onClose,
  children,
}: DomainDrawerProps & { title: string; form: PagesPlan; children: React.ReactNode }) {
  const t = useT()
  const { changes, large, tried, setTried, current } = form
  const review = () => {
    setTried(true)
    if (large || changes.length === 0) return
    plan({
      title: t("domainPages.planTitle", host),
      service: { kind: service.kind, name: service.name },
      changes,
    })
    onClose()
  }
  return (
    <DomainDrawer
      title={title}
      note={tried && changes.length === 0 ? t("domainPages.nothing") : undefined}
      onReview={review}
      onClose={onClose}
    >
      {children}
      {current.ready && !current.server ? (
        <p className="type-meta text-secondary">{t("domainPages.noServerHint")}</p>
      ) : null}
    </DomainDrawer>
  )
}

/** The pages for `keys` as one title and text with a preview, or as HTML. */
function PageFields({ form, keys }: { form: PagesPlan; keys: readonly PageKey[] }) {
  const t = useT()
  const { current, edited, setEdited, tried, large } = form
  const shown = (key: PageKey) => edited[key] ?? current.stored?.[key] ?? current.defaults[key]
  const text = sharedText(keys.map(shown))
  const [html, setHtml] = useState<boolean>()
  const write = (next: Partial<Pages>) => setEdited({ ...edited, ...next })
  const all = (page: string) => write(Object.fromEntries(keys.map((key) => [key, page])))
  if (!current.ready) return null
  if (html ?? text === undefined)
    return (
      <HtmlFields
        keys={keys}
        shown={shown}
        errors={tried && large ? [t("domainPages.tooLarge")] : []}
        onEdit={(key, page) => write({ [key]: page })}
        onSimple={() => {
          if (!text) all(current.defaults[keys[0] ?? "maintenance"])
          setHtml(false)
        }}
      />
    )
  const said = text ?? { heading: "", line: "" }
  return (
    <TextFields
      text={said}
      onChange={(next) => all(pageWith(t, current.title, next))}
      onHtml={() => setHtml(true)}
    />
  )
}

function TextFields({
  text,
  onChange,
  onHtml,
}: {
  text: PageText
  onChange: (text: PageText) => void
  onHtml: () => void
}) {
  const t = useT()
  return (
    <>
      <figure className="flex flex-col gap-1.5">
        <figcaption className="text-sm font-medium text-main">
          {t("domainPages.preview")}
        </figcaption>
        <Card>
          <CardBody>
            <div className="flex min-h-44 flex-col items-center justify-center gap-2 text-center">
              <p className="type-title wrap-anywhere text-main">{text.heading}</p>
              <p className="text-sm wrap-anywhere text-secondary">{text.line}</p>
            </div>
          </CardBody>
        </Card>
      </figure>
      <FormField label={t("domainPages.heading")}>
        <Input
          value={text.heading}
          onChange={(event) => onChange({ ...text, heading: event.target.value })}
        />
      </FormField>
      <FormField label={t("domainPages.line")} hint={t("domainPages.pagesHint")}>
        <Input
          value={text.line}
          onChange={(event) => onChange({ ...text, line: event.target.value })}
        />
      </FormField>
      <Button variant="ghost" className="-ms-3 self-start" onClick={onHtml}>
        {t("domainPages.asHtml")}
      </Button>
    </>
  )
}

const codes: Record<PageKey, string> = {
  maintenance: "503",
  badGateway: "502",
  serviceUnavailable: "503",
  gatewayTimeout: "504",
}

function HtmlFields({
  keys,
  shown,
  errors,
  onEdit,
  onSimple,
}: {
  keys: readonly PageKey[]
  shown: (key: PageKey) => string
  errors: string[]
  onEdit: (key: PageKey, html: string) => void
  onSimple: () => void
}) {
  const t = useT()
  const [key, setKey] = useState<PageKey>(keys[0] ?? "maintenance")
  return (
    <>
      {keys.length > 1 ? (
        <Segmented
          label={t("domainPages.page")}
          value={key}
          options={keys.map((value) => ({ value, label: codes[value] }))}
          onChange={setKey}
        />
      ) : null}
      <FormField label={t("domainPages.html")} hint={t("domainPages.pagesHint")} errors={errors}>
        <Textarea
          mono
          className="max-h-96 min-h-64"
          value={shown(key)}
          spellCheck={false}
          onChange={(event) => onEdit(key, event.target.value)}
        />
      </FormField>
      <Button
        variant="ghost"
        className="-ms-3 self-start"
        data-testid="page-as-text"
        onClick={onSimple}
      >
        {t("domainPages.asText")}
      </Button>
    </>
  )
}
