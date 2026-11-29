import type { Locale } from "@/i18n"

/** A page on oss.zeabur.com, in the reader's language. */
function siteUrl(locale: Locale, path: string): string {
  const prefix = locale === "en" ? "" : `/${locale}`
  return `https://oss.zeabur.com${prefix}/${path}/`
}

/** A page of Zeabur's docs on oss.zeabur.com, in the reader's language, at a heading's anchor. */
export function docsUrl(locale: Locale, page: string, anchor?: string): string {
  const hash = anchor ? `#${encodeURIComponent(anchor)}` : ""
  return `${siteUrl(locale, `docs/zeabur/${page}`)}${hash}`
}

/** A template's page on oss.zeabur.com, with its README, in the reader's language. */
export function templateUrl(locale: Locale, id: string): string {
  return siteUrl(locale, `catalog/templates/${encodeURIComponent(id)}`)
}
