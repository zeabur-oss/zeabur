import CaretDownIcon from "~icons/ph/caret-down"

import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { podRuns, shortPodName, type Pod } from "@/model/service"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import { Select } from "@zeabur-oss/design-system/components/select"

/** Whose files are shown: the replica, and the container when it has several. */
export function ReplicaPicker({
  kind,
  pods,
  pod,
  containers,
  container,
  onPod,
  onContainer,
}: {
  /** Of the service or database the replicas belong to. */
  kind: string
  pods: Pod[]
  pod: Pod
  containers: string[]
  container: string
  onPod: (pod: string) => void
  onContainer: (container: string) => void
}) {
  const t = useT()
  const short = (p: Pod) => shortPodName({ kind }, p)
  return (
    <div className="flex max-w-full min-w-0 items-center gap-1 @2xl:flex-col @2xl:items-stretch">
      {pods.length > 1 ? (
        <Menu>
          <MenuTrigger
            render={
              <Button
                variant="ghost"
                size="sm"
                className="@2xl:justify-start"
                aria-label={`${t("files.replica")} ${pod.name}`}
                title={pod.name}
              />
            }
          >
            <StatusDot health={pod.health} />
            <span className="truncate type-mono" translate="no">
              {short(pod)}
            </span>
            <CaretDownIcon aria-hidden="true" data-icon="inline-end" />
          </MenuTrigger>
          <MenuContent align="start">
            {pods.map((p) => (
              <MenuItem key={p.name} onClick={() => onPod(p.name)}>
                <StatusDot health={p.health} />
                <span className="flex-1 type-mono" translate="no">
                  {short(p)}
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
    </div>
  )
}
