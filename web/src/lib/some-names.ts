import type { Translate } from "@/i18n"

const SHOWN = 3

/** The first names in a sentence, and how many more there are. */
export const someNames = (t: Translate, names: readonly string[]): string =>
  t("common.list", [
    ...names.slice(0, SHOWN),
    ...(names.length > SHOWN ? [t("common.more", names.length - SHOWN)] : []),
  ])
