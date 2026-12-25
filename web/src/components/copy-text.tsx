import CheckIcon from "~icons/ph/check"
import CopyIcon from "~icons/ph/copy"

import { Button } from "@zeabur-oss/design-system/components/button"
import { useT } from "@/i18n"
import { useCopied, type Copy } from "@/lib/copy"

/** A labelled button that copies text made when it is pressed. */
export function CopyText({
  value,
  label,
  primary = false,
  size = "sm",
}: {
  value: () => string | Promise<string | Copy>
  label: string
  /** The one thing the reader can do, such as handing a cluster's problem to its administrator. */
  primary?: boolean
  size?: "sm" | "default"
}) {
  const t = useT()
  const { copied, copy } = useCopied()
  return (
    <Button
      variant={primary ? "default" : "ghost"}
      size={size}
      onClick={async () => {
        const made = await value()
        if (typeof made === "string") await copy(made)
        else await copy(made.text, made.onCopied)
      }}
      aria-live="polite"
    >
      {copied ? (
        <CheckIcon aria-hidden="true" data-icon="inline-start" />
      ) : (
        <CopyIcon aria-hidden="true" data-icon="inline-start" />
      )}
      {copied ? t("common.copied") : label}
    </Button>
  )
}
