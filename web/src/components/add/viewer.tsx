import { useT } from "@/i18n"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"

/** In place of a form, for someone whose role adds nothing to the project. */
export function Viewer({ project }: { project: string }) {
  const t = useT()
  return (
    <Empty variant="outline">
      <EmptyHeader>
        <EmptyMedia>
          <Illustration kind="forbidden" />
        </EmptyMedia>
        <EmptyDescription>{t("add.viewer", project)}</EmptyDescription>
      </EmptyHeader>
    </Empty>
  )
}
