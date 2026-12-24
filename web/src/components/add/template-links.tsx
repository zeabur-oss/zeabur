// What to read about a template, each behind its own link: how to use it, what to know before it
// runs, its objects as YAML, its licence and its homepage.
import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"

import { templateReadmeQuery } from "@/api/queries"
import { Readme } from "@/components/add/template-readme"
import { FormDrawer } from "@/components/plan/plan-drawer"
import { useI18n, useT } from "@/i18n"
import {
  generatedIn,
  licenseNames,
  riskWords,
  summaryWords,
  type AppTemplate,
} from "@/model/app-templates"

const link = "type-body text-secondary hover:text-main"

export function TemplateLinks({
  template,
  children,
}: {
  template: AppTemplate
  /** The page's own link. */
  children?: ReactNode
}) {
  const t = useT()
  const { locale } = useI18n()
  const readme = useQuery(templateReadmeQuery(template.id, locale))
  const { names, joined, text } = licenseNames(template.license)
  const licenses =
    joined === "mixed" ? text : joined === "or" ? names.join(" / ") : t("common.list", names)
  const noted = template.risks.length > 0 || template.summary || generatedIn(template).length > 0
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        {readme.data ? (
          <DrawerLink label={t("add.templateGuide")}>
            <div lang={readme.data.language === locale ? undefined : "en"}>
              <Readme blocks={readme.data.blocks} />
            </div>
          </DrawerLink>
        ) : null}
        {readme.isError && template.documentation ? (
          <OutLink href={template.documentation}>{t("add.templateGuide")}</OutLink>
        ) : null}
        {noted ? (
          <DrawerLink label={t("deploy.notes")}>
            <Notes template={template} />
          </DrawerLink>
        ) : null}
        {children}
      </div>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <span className="type-body text-secondary" translate="no">
          {licenses}
        </span>
        <OutLink href={template.homepage}>{t("settings.homepage")}</OutLink>
      </div>
    </div>
  )
}

export function LinkButton({ onClick, children }: { onClick: () => void; children: ReactNode }) {
  return (
    <button type="button" onClick={onClick} className={link}>
      {children}
    </button>
  )
}

function DrawerLink({ label, children }: { label: string; children: ReactNode }) {
  const [open, setOpen] = useState(false)
  return (
    <>
      <LinkButton onClick={() => setOpen(true)}>{label}</LinkButton>
      {open ? (
        <FormDrawer title={label} footer={undefined} onClose={() => setOpen(false)}>
          {children}
        </FormDrawer>
      ) : null}
    </>
  )
}

function OutLink({ href, children }: { href: string; children: string }) {
  const t = useT()
  return (
    <a
      href={href}
      target="_blank"
      rel="noreferrer noopener"
      className={`inline-flex items-center gap-1 ${link}`}
    >
      {children}
      <ArrowSquareOutIcon className="size-3" aria-hidden="true" />
      <span className="sr-only">{t("settings.opensInNewTab")}</span>
    </a>
  )
}

/** Where the generated passwords are kept, and what the template's author says to know. */
function Notes({ template }: { template: AppTemplate }) {
  const t = useT()
  const { locale } = useI18n()
  const summary = summaryWords(template, locale)
  const generated = generatedIn(template)
  return (
    <div className="flex flex-col gap-5">
      {generated.length > 0 ? (
        <p className="type-body text-main">{t("plan.generated", t("common.list", generated))}</p>
      ) : null}
      {summary || template.risks.length > 0 ? (
        <p className="type-body text-secondary">{t("add.templateRisksBody")}</p>
      ) : null}
      {summary ? (
        <p className="type-body text-main" lang={summary.english ? "en" : undefined}>
          {summary.text}
        </p>
      ) : null}
      {template.risks.length > 0 ? (
        <ul className="flex flex-col gap-4">
          {template.risks.map((r) => {
            const words = riskWords(r, locale)
            return (
              <li
                key={r.risk}
                className="flex flex-col gap-1"
                lang={words.english ? "en" : undefined}
                translate={words.english ? "no" : undefined}
              >
                <span className="text-sm font-medium text-main">{words.risk}</span>
                <span className="type-body text-secondary">
                  <span className="font-medium">{t("add.templateRiskFix")}</span> {words.mitigation}
                </span>
              </li>
            )
          })}
        </ul>
      ) : null}
    </div>
  )
}
