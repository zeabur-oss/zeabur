import { useQuery } from "@tanstack/react-query"
import { Select } from "@zeabur-oss/design-system/components/select"

import { serviceSizesQuery } from "@/api/queries"
import { SizeDetail } from "@/components/amount-input"
import { FormField } from "@/components/form-field"
import { useT } from "@/i18n"
import { imageSizes, type ImageSize } from "@/model/image-service"

/** Small, medium or large, with the CPU and memory each reserves. */
export function ImageSizeField({
  size,
  onSize,
}: {
  size: ImageSize
  onSize: (size: ImageSize) => void
}) {
  const t = useT()
  const resources = useQuery(serviceSizesQuery).data?.items.find((p) => p.size === size)
  return (
    <FormField
      label={t("db.field.size")}
      hint={resources ? <SizeDetail resources={resources} /> : undefined}
    >
      <Select
        size="sm"
        value={size}
        onValueChange={(value) => onSize(value as ImageSize)}
        items={imageSizes.map((p) => ({ value: p, label: t(`db.size.${p}`) }))}
      />
    </FormField>
  )
}
