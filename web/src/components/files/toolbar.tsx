import { useState, type ComponentType, type ReactNode, type SVGProps } from "react"
import { toast } from "sonner"
import BackIcon from "~icons/ph/arrow-left"
import ForwardIcon from "~icons/ph/arrow-right"
import UpIcon from "~icons/ph/arrow-up"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretRightIcon from "~icons/ph/caret-right"
import ListIcon from "~icons/ph/list-bullets"
import SearchIcon from "~icons/ph/magnifying-glass"
import PlusIcon from "~icons/ph/plus"
import GridIcon from "~icons/ph/squares-four"
import XIcon from "~icons/ph/x"

import { Items, type Item } from "@/components/files/menus"
import type { At, FileSource } from "@/components/files/source"
import type { Dropping } from "@/components/files/use-dropping"
import { useT } from "@/i18n"
import { join, stepsOf } from "@/lib/paths"
import { cn } from "@/lib/utils"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import { ToggleGroup, ToggleGroupItem } from "@zeabur-oss/design-system/components/toggle-group"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

export type View = "list" | "icons"

export function Tool({
  label,
  icon: Shape,
  disabled = false,
  onClick,
}: {
  label: string
  icon: ComponentType<SVGProps<SVGSVGElement>>
  disabled?: boolean
  onClick: () => void
}) {
  return (
    <Tooltip content={label}>
      <Button
        variant="muted"
        size="icon-sm"
        aria-label={label}
        disabled={disabled}
        onClick={onClick}
      >
        <Shape aria-hidden="true" />
      </Button>
    </Tooltip>
  )
}

export function Moves({
  onBack,
  onForward,
  onUp,
}: {
  /** Each is absent where there is nowhere to go. */
  onBack?: () => void
  onForward?: () => void
  onUp?: () => void
}) {
  const t = useT()
  const none = () => undefined
  return (
    <span className="flex shrink-0">
      <span className="hidden @2xl:flex">
        <Tool label={t("files.back")} icon={BackIcon} disabled={!onBack} onClick={onBack ?? none} />
        <Tool
          label={t("files.forward")}
          icon={ForwardIcon}
          disabled={!onForward}
          onClick={onForward ?? none}
        />
      </span>
      <Tool label={t("files.up")} icon={UpIcon} disabled={!onUp} onClick={onUp ?? none} />
    </span>
  )
}

/** Where the person is, each folder of which opens; the rest of the field takes a typed path. */
export function PathField({
  source,
  at,
  dropping,
  onGo,
}: {
  source: FileSource
  at: At
  dropping: Dropping
  onGo: (at: At) => void
}) {
  const t = useT()
  const path = at.file === undefined ? at.folder : join(at.folder, at.file)
  const [typed, setTyped] = useState<string>()
  const find = async (text: string) => {
    const wanted = `/${text.split("/").filter(Boolean).join("/")}`
    const found = await source.locate(wanted).catch(() => undefined)
    if (!found) {
      toast.error(t("files.noPath", wanted))
      return
    }
    setTyped(undefined)
    onGo(found)
  }
  const steps = [{ path: "/", name: "/" }, ...stepsOf(path)]
  return (
    <div className="order-last flex h-8 min-w-0 basis-full items-center rounded-md bg-muted/60 px-1 @2xl:order-none @2xl:flex-1 @2xl:basis-0">
      {typed === undefined ? (
        <>
          <nav aria-label={t("files.location")} className="flex min-w-0 items-center">
            {steps.map((step, index) => {
              const last = index === steps.length - 1
              return (
                <span key={step.path} className="flex min-w-0 items-center">
                  {index > 1 ? (
                    <CaretRightIcon aria-hidden="true" className="size-3 shrink-0 text-tertiary" />
                  ) : null}
                  <button
                    type="button"
                    aria-current={last ? "location" : undefined}
                    title={step.name}
                    translate="no"
                    {...(last ? undefined : dropping.onto(step.path))}
                    onClick={() => (last ? undefined : onGo({ folder: step.path }))}
                    className={cn(
                      "flex h-6 min-w-0 items-center rounded px-1.5 type-mono transition-colors hover:bg-v2-surface-hover hover:text-main",
                      index === 0 && "shrink-0",
                      last ? "text-main" : "text-secondary",
                      !last && dropping.over === step.path && "bg-(--brand-soft)",
                    )}
                  >
                    <span className="truncate">{step.name}</span>
                  </button>
                </span>
              )
            })}
          </nav>
          <button
            type="button"
            aria-label={t("files.typePath")}
            onClick={() => setTyped(path)}
            className="h-full min-w-6 flex-1 cursor-text rounded"
          />
        </>
      ) : (
        <input
          autoFocus
          aria-label={t("files.typePath")}
          spellCheck={false}
          autoCapitalize="none"
          value={typed}
          onFocus={(event) => event.target.select()}
          onChange={(event) => setTyped(event.target.value)}
          onBlur={() => setTyped(undefined)}
          onKeyDown={(event) => {
            if (event.key === "Escape") setTyped(undefined)
            if (event.key === "Enter" && !event.nativeEvent.isComposing) void find(typed)
          }}
          className="h-full min-w-0 flex-1 bg-transparent px-1.5 type-mono text-main outline-none"
        />
      )}
    </div>
  )
}

export function SearchField({
  text,
  onText,
  onList,
}: {
  /** Absent while the search is closed. */
  text: string | undefined
  onText: (text: string | undefined) => void
  /** Moves to the first result. */
  onList: () => void
}) {
  const t = useT()
  if (text === undefined)
    return <Tool label={t("files.search")} icon={SearchIcon} onClick={() => onText("")} />
  return (
    <span className="flex h-8 w-44 items-center gap-1.5 rounded-md bg-muted/60 pr-1 pl-2 text-secondary">
      <SearchIcon aria-hidden="true" className="size-4 shrink-0" />
      <input
        autoFocus
        aria-label={t("files.searchHere")}
        placeholder={t("files.search")}
        value={text}
        onChange={(event) => onText(event.target.value)}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return
          if (event.key === "Escape") onText(undefined)
          if (event.key === "ArrowDown") {
            event.preventDefault()
            onList()
          }
        }}
        className="min-w-0 flex-1 bg-transparent text-sm text-main outline-none"
      />
      <Button
        variant="muted"
        size="icon-xs"
        aria-label={t("files.closeSearch")}
        onClick={() => onText(undefined)}
      >
        <XIcon aria-hidden="true" />
      </Button>
    </span>
  )
}

export function ViewSwitch({
  view,
  className,
  onView,
}: {
  view: View
  className?: string
  onView: (view: View) => void
}) {
  const t = useT()
  return (
    <ToggleGroup
      size="sm"
      className={className}
      aria-label={t("files.view")}
      value={[view]}
      onValueChange={([next]) => {
        if (next === "list" || next === "icons") onView(next)
      }}
    >
      <ToggleGroupItem value="list" aria-label={t("files.view.list")}>
        <ListIcon aria-hidden="true" className="size-4" />
      </ToggleGroupItem>
      <ToggleGroupItem value="icons" aria-label={t("files.view.icons")}>
        <GridIcon aria-hidden="true" className="size-4" />
      </ToggleGroupItem>
    </ToggleGroup>
  )
}

/** The menu of what can be made here; with `why` it is disabled and says why. */
export function AddMenu({
  items,
  why,
  className,
}: {
  items: Item[]
  why?: string
  className?: string
}) {
  const t = useT()
  const words: ReactNode = (
    <>
      <PlusIcon aria-hidden="true" />
      <span className="hidden @md:inline">{t("files.add")}</span>
      <CaretDownIcon aria-hidden="true" className="size-3.5 text-secondary" />
    </>
  )
  if (why)
    return (
      <Tooltip content={why}>
        <span className={cn("inline-flex", className)} tabIndex={0}>
          <Button variant="secondary" size="sm" aria-label={t("files.add")} disabled>
            {words}
          </Button>
          <span className="sr-only">{why}</span>
        </span>
      </Tooltip>
    )
  if (items.length === 0) return null
  return (
    <Menu>
      <MenuTrigger
        render={
          <Button variant="secondary" size="sm" aria-label={t("files.add")} className={className} />
        }
      >
        {words}
      </MenuTrigger>
      <MenuContent align="end">
        <Items groups={[items]} />
      </MenuContent>
    </Menu>
  )
}
