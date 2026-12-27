import { Select } from "@zeabur-oss/design-system/components/select"

import { localeNames, locales, useI18n } from "@/i18n"

export function LanguageSelect({ id, size }: { id?: string; size?: "sm" }) {
  const { t, locale, setLocale } = useI18n()
  return (
    <Select
      id={id}
      size={size}
      aria-label={id ? undefined : t("desktop.language")}
      items={locales.map((l) => ({ value: l, label: localeNames[l], lang: l }))}
      value={locale}
      onValueChange={setLocale}
    />
  )
}
