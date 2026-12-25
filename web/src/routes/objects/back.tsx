import { Link, type LinkProps } from "@tanstack/react-router"
import type { ReactNode } from "react"
import ArrowLeftIcon from "~icons/ph/arrow-left"

import { cn } from "@/lib/utils"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"

export const Back = ({ link, children }: { link: LinkProps; children: ReactNode }) => (
  <Link
    {...link}
    className={cn(buttonVariants({ variant: "ghost", size: "sm" }), "-ml-2 self-start")}
  >
    <ArrowLeftIcon aria-hidden="true" data-icon="inline-start" />
    {children}
  </Link>
)
