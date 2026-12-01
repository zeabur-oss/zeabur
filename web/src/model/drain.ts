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
