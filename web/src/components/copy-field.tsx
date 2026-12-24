import { refusedCopy } from "@/lib/copy"
import { CopyInput } from "@zeabur-oss/design-system/components/copy-input"

/** A value in a field with a copy button. */
export function CopyField({
  value,
  label,
  onCopy,
}: {
  value: string
  label: string
  onCopy?: () => void
}) {
  return (
    <CopyInput
      value={value}
      copyLabel={label}
      onCopy={onCopy}
      onCopyError={() => refusedCopy.set({ text: value, onCopied: onCopy })}
    />
  )
}
