import CaretDownIcon from "~icons/ph/caret-down"

import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { podRuns, type Pod } from "@/model/service"

import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuTrigger, MenuContent, MenuItem } from "@zeabur-oss/design-system/components/menu"
import { Select } from "@zeabur-oss/design-system/components/select"

/** Whose files are shown: the replica, and the container when it has several. */
export function ReplicaPicker({
  nameOf,
  pods,
  pod,
  containers,
  container,
  onPod,
  onContainer,
}: {
  /** The short name of a replica. */
  nameOf: (pod: Pod) => string
  pods: Pod[]
  /** None when the one in the address is gone. */
  pod: Pod | undefined
  containers: string[]
  container: string | undefined
  onPod: (pod: string) => void
  onContainer: (container: string) => void
}) {
  const t = useT()
  return (
    <div className="flex max-w-full min-w-0 items-center gap-1 @2xl:flex-col @2xl:items-stretch">
      {pods.length > 1 || (!pod && pods.length > 0) ? (
        <Menu>
          <MenuTrigger
            render={
              <Button
                variant="ghost"
                className="min-w-0 shrink @2xl:justify-start"
                aria-label={pod ? `${t("files.replica")} ${pod.name}` : undefined}
                title={pod?.name}
              />
            }
          >
            {pod ? (
              <>
                <StatusDot health={pod.health} />
                <span className="truncate font-mono" translate="no">
                  {nameOf(pod)}
                </span>
              </>
            ) : (
              t("files.chooseReplica")
            )}
            <CaretDownIcon aria-hidden="true" />
          </MenuTrigger>
          <MenuContent align="start">
            {pods.map((p) => (
              <MenuItem
                key={p.name}
                onClick={() => onPod(p.name)}
                description={
                  <span translate={podRuns(p) ? "no" : undefined}>
                    {podRuns(p) ? p.node : t("files.notRunning")}
                  </span>
                }
              >
                <StatusDot health={p.health} />
                <span className="font-mono" translate="no">
                  {nameOf(p)}
                </span>
              </MenuItem>
            ))}
          </MenuContent>
        </Menu>
      ) : null}
      {containers.length > 1 || (pod && !container && containers.length > 0) ? (
        <ContainerSelect containers={containers} container={container} onContainer={onContainer} />
      ) : null}
    </div>
  )
}

function ContainerSelect({
  containers,
  container,
  onContainer,
}: {
  containers: string[]
  container: string | undefined
  onContainer: (container: string) => void
}) {
  const t = useT()
  return (
    <Select
      value={container ?? ""}
      items={[
        ...(container ? [] : [{ value: "", label: t("files.chooseContainer") }]),
        ...containers.map((c) => ({ value: c, label: c })),
      ]}
      onValueChange={onContainer}
      aria-label={t("files.container")}
      translate="no"
    />
  )
}
