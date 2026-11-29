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
  deleteEmptydirData: true,
  force: false,
  timeout: "",
}

/** Whether `timeout` is a duration kubectl takes, such as `90s`, `5m` or `1h30m`; empty is none. */
export const validTimeout = (timeout: string) =>
  timeout === "" || /^(\d+h)?(\d+m)?(\d+s)?$/.test(timeout)

/** Leaves out Zeabur's terminal pods, so the drain does not evict the terminal it runs in. */
const NOT_TOOLS = "--pod-selector='!zeabur.com/tools'"

/** The command typed into the kubectl terminal. */
export function drainCommand(node: string, options: DrainOptions): string {
  const flags = [
    options.ignoreDaemonsets ? "--ignore-daemonsets" : undefined,
    options.deleteEmptydirData ? "--delete-emptydir-data" : undefined,
    options.force ? "--force" : undefined,
    options.timeout && validTimeout(options.timeout) ? `--timeout=${options.timeout}` : undefined,
  ].filter((flag) => flag !== undefined)
  return ["kubectl drain", node, ...flags, NOT_TOOLS].join(" ")
}
