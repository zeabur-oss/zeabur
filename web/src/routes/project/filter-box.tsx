import type { ComponentProps } from "react"

import { FilterField } from "@/components/filter-field"

export function FilterBox(props: ComponentProps<typeof FilterField>) {
  return <FilterField wide {...props} />
}
