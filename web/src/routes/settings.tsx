import { CardBody, CardRow, Card } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"
import { useQuery } from "@tanstack/react-query"
import { useId } from "react"
import DesktopIcon from "~icons/ph/desktop"
import MoonIcon from "~icons/ph/moon"
import SunIcon from "~icons/ph/sun"

import { accountQuery } from "@/api/members"
import { publicAddressesQuery } from "@/api/queries"
import { Command, Segmented } from "@/components/bits"
import { DocsLink } from "@/components/docs-link"
import { localeName, locales, useI18n, useT } from "@/i18n"
import { docsMarkdownUrl } from "@/lib/docs"
import { timeZoneChoice } from "@/lib/stores"
import { AccountPanels } from "@/routes/account"
import { setTheme, useTheme, type ThemeChoice } from "@/theme"
import { Select } from "@zeabur-oss/design-system/components/select"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

/** The person's own page: who they are, what they can open, how to reach the cluster from a
 * terminal, and their preferences. The cluster's own settings are under Cluster. */
export function SettingsPage() {
  const t = useT()
  const account = useQuery(accountQuery)
  return (
    <PageColumn width="content" className="my-6 md:my-8">
      <div className="flex flex-col gap-4">
        <PageHeader title={t("settings.title")} />
        <AccountPanels />
        {account.data?.manageSignInUrl ? <Terminal /> : null}
        <Preferences />
      </div>
    </PageColumn>
  )
}

function Preferences() {
  const t = useT()
  const { locale, setLocale } = useI18n()
  const theme = useTheme()
  const zone = timeZoneChoice.useValue()
  const languageId = useId()
  const themes: [ThemeChoice, typeof SunIcon][] = [
    ["system", DesktopIcon],
    ["light", SunIcon],
    ["dark", MoonIcon],
  ]
  const browserZone = new Intl.DateTimeFormat().resolvedOptions().timeZone
  return (
    <Section title={t("settings.preferences")}>
      <Card>
        <CardRow
          label={<label htmlFor={languageId}>{t("settings.language")}</label>}
          description={t("settings.languageHint")}
        >
          <Select
            id={languageId}
            value={locale}
            onValueChange={setLocale}
            items={locales.map((value) => ({
              value,
              label: localeName(value),
              lang: value,
            }))}
          />
        </CardRow>
        <CardRow label={t("settings.theme")}>
          <Segmented
            label={t("settings.theme")}
            value={theme}
            onChange={setTheme}
            options={themes.map(([value, ThemeIcon]) => ({
              value,
              label: (
                <>
                  <ThemeIcon aria-hidden="true" />
                  {t(`theme.${value}`)}
                </>
              ),
            }))}
          />
        </CardRow>
        <CardRow
          label={t("settings.timeZone")}
          description={t("settings.timeZoneHint", browserZone)}
        >
          <Segmented
            label={t("settings.timeZone")}
            value={zone}
            onChange={timeZoneChoice.set}
            options={[
              { value: "browser", label: t("settings.timeZoneDevice") },
              { value: "utc", label: "UTC" },
            ]}
          />
        </CardRow>
      </Card>
    </Section>
  )
}

/** kubectl, `zeaburctl ui` and `zeaburctl up` as the person, through a kubeconfig that signs in
 * with Zeabur Identity; an agent writes it from the docs page. */
function Terminal() {
  const t = useT()
  const { locale } = useI18n()
  const apiServer = useQuery(publicAddressesQuery).data?.apiServer
  const prompt = t(
    "settings.terminalPrompt",
    window.location.origin,
    docsMarkdownUrl(locale, "deploy/from-outside"),
    apiServer ?? undefined,
  )
  return (
    <Section title={t("settings.terminal")}>
      <Card>
        <CardBody>
          <div className="flex flex-col gap-3">
            <p className="text-sm text-secondary">{t("settings.terminalLead")}</p>
            <Command text={prompt} />
            {apiServer ? (
              <div className="flex flex-col gap-1.5">
                <p className="text-sm text-secondary">{t("settings.terminalApiServer")}</p>
                <Command text={apiServer} />
              </div>
            ) : null}
            <DocsLink page="deploy/from-outside">{t("settings.terminalSteps")}</DocsLink>
          </div>
        </CardBody>
      </Card>
    </Section>
  )
}
