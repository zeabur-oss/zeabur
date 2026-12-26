import type { Schemas } from "@/api/client"
import type { Health, Service } from "@/model/service"

export type Alert = Schemas.FalcoAlert

/** The alerts about the pods of `service`. */
export const alertsOf = (alerts: Alert[], service: Pick<Service, "kind" | "name">) =>
  alerts.filter(({ workload }) => workload?.kind === service.kind && workload.name === service.name)

/** The alerts about a pod of no service; an empty name is for those without a pod. */
export const alertsOfPod = (alerts: Alert[], name: string) =>
  alerts.filter(({ workload, pod }) => !workload && (pod ?? "") === name)

export const alertHealth: Record<Alert["severity"], Health> = {
  critical: "fail",
  high: "fail",
  medium: "warn",
  low: "idle",
  info: "idle",
}

/** Whether a reading of the reports has alerts to list or fields that did not read. */
export const hasNews = (data: Pick<Schemas.RuntimeAlerts, "items" | "errors">) =>
  data.items.length > 0 || data.errors.length > 0

/** What the rules Falco ships say was done, in our words, by the rule's name. */
const RULES = {
  "Terminal shell in container": "terminal",
  "Run shell untrusted": "shell",
  "Read sensitive file untrusted": "passwords",
  "Read sensitive file trusted after startup": "passwords",
  "Directory traversal monitored file read": "traversal",
  "System user interactive": "systemUser",
  "Contact K8S API Server From Container": "api",
  "Netcat Remote Code Execution in Container": "netcat",
  "Search Private Keys or Passwords": "searchKeys",
  "Find AWS Credentials": "awsKeys",
  "Clear Log Activities": "clearLogs",
  "Remove Bulk Data from Disk": "wipe",
  "Create Symlink Over Sensitive Files": "link",
  "Create Hardlink Over Sensitive Files": "link",
  "Packet socket created in container": "packets",
  "Redirect STDOUT/STDIN to Network Connection in Container": "remoteShell",
  "Linux Kernel Module Injection Detected": "kernel",
  "Debugfs Launched in Privileged Container": "escape",
  "Detect release_agent File Container Escapes": "escape",
  "PTRACE attached to process": "attach",
  "PTRACE anti-debug attempt": "antiDebug",
  "Execution from /dev/shm": "memory",
  "Fileless execution via memfd_create": "memory",
  "Drop and execute new binary in container": "newProgram",
  "Disallowed SSH Connection Non Standard Port": "ssh",
} as const
export type Behavior = (typeof RULES)[keyof typeof RULES]

const isKnown = (rule: string): rule is keyof typeof RULES => Object.hasOwn(RULES, rule)

/** Undefined for a rule Zeabur has no words for, such as one of the person's own. */
export const behaviorOf = (rule: string): Behavior | undefined =>
  isKnown(rule) ? RULES[rule] : undefined
