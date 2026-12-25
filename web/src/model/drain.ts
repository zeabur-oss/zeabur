import { rules } from "@/api/rules"

/** The `kubectl drain` flags the node menu offers. */
export interface DrainOptions {
  ignoreDaemonsets: boolean
  deleteEmptydirData: boolean
  force: boolean
  /** A duration such as `5m`; empty for none. */
  timeout: string
}

export const defaultDrain: DrainOptions = {
  ignoreDaemonsets: true,
  deleteEmptydirData: false,
  force: false,
  timeout: "",
}

/** Whether `timeout` is a duration kubectl takes, such as `90s`, `5m` or `1h30m`; empty is none. */
export const validTimeout = (timeout: string) =>
  timeout === "" || /^(\d+h)?(\d+m)?(\d+s)?$/.test(timeout)

const NOT_TOOLS = rules.DrainPodSelector.default

/** A dry run tries again every 5 seconds while a budget refuses a pod, so it needs an end. */
const DRY_RUN = ["--dry-run=server", "--timeout=10s"]

/** The command typed into the kubectl terminal. A dry run evicts nothing. */
export function drainCommand(node: string, options: DrainOptions, dryRun = false): string {
  const flags = [
    options.ignoreDaemonsets ? "--ignore-daemonsets" : undefined,
    options.deleteEmptydirData ? "--delete-emptydir-data" : undefined,
    options.force ? "--force" : undefined,
    ...(dryRun
      ? DRY_RUN
      : [options.timeout && validTimeout(options.timeout) && `--timeout=${options.timeout}`]),
  ].filter(Boolean)
  return ["kubectl drain", node, ...flags, NOT_TOOLS].join(" ")
}
