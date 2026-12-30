/** The address of a WebSocket of this server. */
export function socketUrl({ protocol, host }: Pick<Location, "protocol" | "host">, path: string) {
  return `${protocol === "https:" ? "wss:" : "ws:"}//${host}${path}`
}
