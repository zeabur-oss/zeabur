import { useId } from "react"
import DesktopIcon from "~icons/ph/desktop"
import MoonIcon from "~icons/ph/moon"
import SunIcon from "~icons/ph/sun"

import { Hint, Panel, Row, Rows, Segmented } from "@/components/bits"
import { Select } from "@zeabur-oss/design-system/components/select"
import { localeName, locales, useI18n, useT } from "@/i18n"
import { setTheme, useTheme, type ThemeChoice } from "@/theme"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

/** Personal preferences; the cluster's own settings are under Cluster. */
export function SettingsPage() {
  const t = useT()
  const { locale, setLocale } = useI18n()
  const theme = useTheme()
  const languageId = useId()
  const themes: [ThemeChoice, typeof SunIcon][] = [
    ["system", DesktopIcon],
    ["light", SunIcon],
    ["dark", MoonIcon],
  ]
  return (
    <PageColumn width="content" gap="md" className="my-6 md:my-8">
      <PageHeader title={t("settings.title")} />

      <Panel title={t("settings.preferences")}>
        <Rows>
          <Row label={<label htmlFor={languageId}>{t("settings.language")}</label>}>
            <div className="flex items-center gap-1.5">
              <Select
                id={languageId}
                value={locale}
                onValueChange={setLocale}
                className="w-64"
                items={locales.map((value) => ({
                  value,
                  label: localeName(value),
                  lang: value,
                }))}
              />
              <Hint label={t("settings.language")}>{t("settings.languageHint")}</Hint>
            </div>
          </Row>
          <Row label={t("settings.theme")}>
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
          </Row>
        </Rows>
      </Panel>
    </PageColumn>
  )
}
