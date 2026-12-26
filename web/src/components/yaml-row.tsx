import { Link } from "@tanstack/react-router"

import { ReadOnlySettings, SettingRow } from "@/components/setting-rows"
import { useT } from "@/i18n"
import type { Ref } from "@/lib/objects"
import { objectsLink } from "@/lib/place"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"

/** From the settings of a service, database or object store to the objects it is made of. */
export function YamlRow({ project, root }: { project: string; root: Ref }) {
  const t = useT()
  return (
    <ReadOnlySettings value={false}>
      <SettingRow label="YAML" hint={t("yaml.rowHint")}>
        <Link
          {...objectsLink(project, root)}
          className={buttonVariants({ variant: "outline", size: "sm" })}
        >
          {t("yaml.open")}
        </Link>
      </SettingRow>
    </ReadOnlySettings>
  )
}
