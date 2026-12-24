import type { ComponentType, SVGProps } from "react"
import ClockIcon from "~icons/ph/clock-countdown-duotone"
import CodeIcon from "~icons/ph/code-duotone"
import BucketIcon from "~icons/ph/cube-duotone"
import DatabaseIcon from "~icons/ph/database-duotone"
import FileArchiveIcon from "~icons/ph/file-archive-duotone"
import FileCodeIcon from "~icons/ph/file-code-duotone"
import FileCssIcon from "~icons/ph/file-css-duotone"
import FileCsvIcon from "~icons/ph/file-csv-duotone"
import FileIcon from "~icons/ph/file-duotone"
import FileHtmlIcon from "~icons/ph/file-html-duotone"
import FileImageIcon from "~icons/ph/file-image-duotone"
import FileJsIcon from "~icons/ph/file-js-duotone"
import FileLockIcon from "~icons/ph/file-lock-duotone"
import FileTextIcon from "~icons/ph/file-text-duotone"
import FileTsIcon from "~icons/ph/file-ts-duotone"
import FolderIcon from "~icons/ph/folder-simple-duotone"
import DiskIcon from "~icons/ph/hard-drive-duotone"
import AllIcon from "~icons/ph/hard-drives-duotone"
import KeyIcon from "~icons/ph/key-duotone"
import LinkIcon from "~icons/ph/link-simple-duotone"
import SlidersIcon from "~icons/ph/sliders-horizontal-duotone"

import type { Mark } from "@/components/files/source"
import { cn } from "@/lib/utils"

type Icon = ComponentType<SVGProps<SVGSVGElement>>

const marks: Record<Mark, Icon> = {
  disk: DiskIcon,
  config: SlidersIcon,
  secret: KeyIcon,
  temp: ClockIcon,
  volume: DatabaseIcon,
  program: CodeIcon,
  all: AllIcon,
  bucket: BucketIcon,
}

const files: [RegExp, Icon][] = [
  [/\.(png|jpe?g|webp|gif|ico|avif|svg)$/i, FileImageIcon],
  [/\.[mc]?jsx?$/, FileJsIcon],
  [/\.[mc]?tsx?$/, FileTsIcon],
  [/\.html?$/, FileHtmlIcon],
  [/\.css$/, FileCssIcon],
  [/\.csv$/, FileCsvIcon],
  [/\.(zip|t?gz|tar|zst|xz|bz2|7z)$/, FileArchiveIcon],
  [/\.(json|ya?ml|toml|sh|xml|py|rb|go|rs|php|java|sql)$|^Dockerfile$/, FileCodeIcon],
  [/\.(key|crt|pem)$/, FileLockIcon],
  [/\.(txt|md|conf|ini|log)$|^hosts$|_VERSION$/, FileTextIcon],
]

const iconOf = (name: string) => files.find(([names]) => names.test(name))?.[1] ?? FileIcon

export function EntryIcon({
  name,
  folder,
  link = false,
  mark,
  large = false,
}: {
  name: string
  folder: boolean
  link?: boolean
  mark?: Mark
  large?: boolean
}) {
  const Shape = mark ? marks[mark] : folder ? FolderIcon : link ? LinkIcon : iconOf(name)
  return (
    <Shape
      aria-hidden="true"
      className={cn(
        "shrink-0",
        large ? "size-14" : "size-5",
        mark || folder ? "text-(--violet-accent)" : "text-secondary",
      )}
    />
  )
}
