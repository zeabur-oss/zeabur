import type { ReactNode } from "react"
import CaretDownIcon from "~icons/ph/caret-down"

import { useT } from "@/i18n"
import { StatusDot } from "@/components/status"
import { cn } from "@/lib/utils"
import { podRuns, shortPodName, type Pod, type Service } from "@/model/service"
import { foldersOf, type Files } from "@/routes/service/file-paths"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import { Select } from "@zeabur-oss/design-system/components/select"

/** Whose files are shown: the replica, and the container when it has several. */
export function Whose({
  service,
  pods,
  pod,
  containers,
  container,
  onPod,
  onContainer,
}: {
  service: Service
  pods: Pod[]
  pod: Pod
  containers: string[]
  container: string
  onPod: (pod: string) => void
  onContainer: (container: string) => void
}) {
  const t = useT()
  if (pods.length < 2 && containers.length < 2) return null
  return (
    <div className="flex max-w-full shrink-0 items-center gap-1">
      {pods.length > 1 ? (
        <Menu>
          <MenuTrigger
            render={
              <Button
                variant="ghost"
                size="sm"
                aria-label={`${t("files.replica")} ${pod.name}`}
                title={pod.name}
              />
            }
          >
            <StatusDot health={pod.health} />
            <span className="type-mono" translate="no">
              {shortPodName(service, pod)}
            </span>
            <CaretDownIcon aria-hidden="true" data-icon="inline-end" />
          </MenuTrigger>
          <MenuContent align="start">
            {pods.map((p) => (
              <MenuItem key={p.name} onClick={() => onPod(p.name)}>
                <StatusDot health={p.health} />
                <span className="flex-1 type-mono" translate="no">
                  {shortPodName(service, p)}
                </span>
                <span className="type-meta" translate={podRuns(p) ? "no" : undefined}>
                  {podRuns(p) ? p.node : t("files.notRunning")}
                </span>
              </MenuItem>
            ))}
          </MenuContent>
        </Menu>
      ) : null}
      {containers.length > 1 ? (
        <Select
          size="sm"
          value={container}
          items={containers.map((c) => ({ value: c, label: c }))}
          onValueChange={onContainer}
          aria-label={t("files.container")}
          translate="no"
        />
      ) : null}
      <span aria-hidden="true" className="mr-1 h-4 w-px shrink-0 bg-v2-border" />
    </div>
  )
}

const step = "flex h-8 min-w-0 items-center rounded-md px-1.5 type-mono transition-colors"

/** The folder or file on screen as a path, each folder of which opens. */
function Path({ path, onOpen }: { path: string; onOpen: (folder: string) => void }) {
  const t = useT()
  const folders = foldersOf(path)
  return (
    <nav aria-label={t("files.location")} className="flex min-w-0 flex-1 items-center">
      <button
        type="button"
        aria-label={t("files.root")}
        aria-current={folders.length === 0 ? "location" : undefined}
        className={cn(step, "shrink-0 text-secondary hover:text-main")}
        onClick={() => onOpen("/")}
      >
        /
      </button>
      {folders.map((folder, index) => {
        const last = index === folders.length - 1
        return (
          <span
            key={folder.path}
            className={cn("flex min-w-0 items-center", last ? "shrink" : "shrink-3")}
            translate="no"
          >
            {index > 0 ? (
              <span aria-hidden="true" className="type-mono text-tertiary">
                /
              </span>
            ) : null}
            {last ? (
              <span aria-current="location" className={cn(step, "text-main")} title={folder.name}>
                <span className="truncate">{folder.name}</span>
              </span>
            ) : (
              <button
                type="button"
                title={folder.name}
                className={cn(step, "text-secondary hover:text-main")}
                onClick={() => onOpen(folder.path)}
              >
                <span className="truncate">{folder.name}</span>
              </button>
            )}
          </span>
        )
      })}
    </nav>
  )
}

/** The card's first row: whose files, where, and what can be done there. */
export function FileBar({
  whose,
  path,
  onOpen,
  children,
}: {
  whose: ReactNode
  path?: string
  onOpen: (folder: string) => void
  children?: ReactNode
}) {
  return (
    <div className="flex min-h-13 flex-wrap items-center gap-x-3 gap-y-1 p-2">
      <div className="flex min-w-0 basis-full items-center @2xl:flex-1 @2xl:basis-0">
        {whose}
        {path === undefined ? null : <Path path={path} onOpen={onOpen} />}
      </div>
      {children ? (
        <div className="flex flex-1 flex-wrap items-center justify-end gap-2 @2xl:flex-none">
          {children}
        </div>
      ) : null}
    </div>
  )
}

/** Every mounted path, the program's folder and all files. */
export function GoTo({ files, onOpen }: { files: Files; onOpen: (path: string) => void }) {
  const t = useT()
  const mounts = files.mounts.filter((m) => m.path !== "/")
  const program =
    files.workingDir && files.workingDir !== "/" && files.reader.kind === "container"
      ? files.workingDir
      : undefined
  const places = [
    ...mounts.map((m) => ({ path: m.path, label: t(`files.kind.${m.kind}`) })),
    ...(program && !mounts.some((m) => m.path === program)
      ? [{ path: program, label: t("files.program") }]
      : []),
    { path: "/", label: t("files.all") },
  ]
  return (
    <Menu>
      <MenuTrigger render={<Button variant="ghost" size="sm" className="mr-auto" />}>
        {t("files.goTo")}
        <CaretDownIcon aria-hidden="true" data-icon="inline-end" />
      </MenuTrigger>
      <MenuContent align="end" className="max-w-(--available-width)">
        {places.map((place) => (
          <MenuItem key={place.path} onClick={() => onOpen(place.path)}>
            <span className="flex-1 whitespace-nowrap">{place.label}</span>
            <span className="min-w-0 truncate type-mono" translate="no">
              {place.path}
            </span>
          </MenuItem>
        ))}
      </MenuContent>
    </Menu>
  )
}
