import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Label } from "@zeabur-oss/design-system/components/label"

/** The box to tick before a change that cannot be undone from here. */
export function ConfirmEffects({
  id,
  text,
  confirmed,
  onConfirm,
}: {
  id: string
  text: string
  confirmed: boolean
  onConfirm: (confirmed: boolean) => void
}) {
  return (
    <div className="flex items-start gap-2">
      <Checkbox id={id} checked={confirmed} onCheckedChange={(on) => onConfirm(on === true)} />
      <Label htmlFor={id}>{text}</Label>
    </div>
  )
}
