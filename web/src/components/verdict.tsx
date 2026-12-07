import { useT } from "@/i18n"
import type { Headline, Trouble } from "@/model/verdict"
import { useStatusWord } from "@/components/status"
import type { Status } from "@/model/service"

export function useHeadline() {
  const t = useT()
  const word = useStatusWord()
  const trouble = (what: Trouble) => {
    switch (what.type) {
      case "reason":
        return t(`reason.${what.word}`)
      case "status":
        return word({ health: "fail", word: what.word } satisfies Status)
      case "healthCheck":
        return t("verdict.trouble.healthCheck")
      case "quota":
        return t("verdict.trouble.quota")
      case "unreachable":
        return t("verdict.trouble.unreachable", what.domain)
      case "notSetUp":
        return t("verdict.trouble.notSetUp", what.domain)
      case "elsewhere":
        return t("verdict.trouble.elsewhere", what.domain)
    }
  }
  // Running, deploying and stopped say the status word the header and the project's cards use.
  return (headline: Headline, status: Status): string =>
    headline.type === "problem" ? t("verdict.problem", trouble(headline.trouble)) : word(status)
}
