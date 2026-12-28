import { docsPrefix, type Locale } from "@/i18n"

/** A page of the docs on oss.zeabur.com, in the reader's language, at a heading's anchor. */
export function docsUrl(
  locale: Locale,
  page: string,
  anchor?: string,
  product: "zeabur" | "builder" = "zeabur",
): string {
  const hash = anchor ? `#${encodeURIComponent(anchor)}` : ""
  return `https://oss.zeabur.com${docsPrefix(locale)}/docs/${product}/${page}/${hash}`
}

/** The Markdown copy of a docs page, which an agent reads more easily than the HTML. */
export function docsMarkdownUrl(locale: Locale, page: string): string {
  return `https://oss.zeabur.com${docsPrefix(locale)}/docs/zeabur/${page}.md`
}
