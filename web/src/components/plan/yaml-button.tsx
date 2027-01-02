import { Button } from "@zeabur-oss/design-system/components/button"

import { useT } from "@/i18n"

/** The one way to the YAML of a change, at the bottom left of its form or dialog. */
export function YamlButton({ onClick, disabled }: { onClick: () => void; disabled?: boolean }) {
  const t = useT()
  return (
    <Button variant="muted" size="sm" className="mr-auto" disabled={disabled} onClick={onClick}>
      {t("tab.yaml")}
    </Button>
  )
}
