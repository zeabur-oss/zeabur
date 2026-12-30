// English: the source of every message key. The other locales are typed as `Messages`, so a key
// missing there (or added there only) is a TypeScript error.
import { didEn, weekdayName, readableSize, type P } from "@/i18n/sentence-parts"
import { core } from "@/i18n/en-core"
import { fixes } from "@/i18n/en-fixes"
import { serverEn } from "@/i18n/server/en"

const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1)
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`
const listEn = (items: string[]) => new Intl.ListFormat("en").format(items)
const weekdayEn = (day: number) => weekdayName("en", day, "long")
type ImagePolicyKey = "patch" | "minor" | "major" | "sameTag"
const imageTakeEn: Record<ImagePolicyKey, string> = {
  patch: "new patch releases",
  minor: "new patch and minor releases",
  major: "every new version",
  sameTag: "each new image pushed under its tag",
}
/** `kindName`'s word within a sentence ("in config file web"); a Kubernetes kind keeps its case. */
const kindInSentence = (kind: string) =>
  /^(Replica|Disk|Secret|Config file)$/.test(kind) ? kind.toLowerCase() : kind
const sentenceCase = (text: string) => text.charAt(0).toUpperCase() + text.slice(1)

/** What a refused verb does, in a phrase: `patch` changes, `create` adds. */
const verbEn: Record<string, string> = {
  get: "read",
  list: "list",
  watch: "watch",
  create: "add",
  update: "change",
  patch: "change",
  delete: "delete",
}

/** The object a problem names: its name, else its resource (in its namespace). */
const thingEn = (p: P) =>
  p.name ?? (p.resource ? `${p.resource}${p.namespace ? ` in ${p.namespace}` : ""}` : "this")

/** A wait in its largest unit, rounded up: 90 s is 2 minutes. */
/** A container by its service, or the service alone when the container has its name. */
const containerEn = (p: P) =>
  !p.service || p.container === p.service
    ? (p.service ?? p.container)
    : `${p.container} in ${p.service}`

const waitEn = (s: number) =>
  s < 60
    ? plural(s, "second", "seconds")
    : s < 3600
      ? plural(Math.ceil(s / 60), "minute", "minutes")
      : plural(Math.ceil(s / 3600), "hour", "hours")

export const en = {
  // Diagnoses, gaps and traces: src/i18n/server
  ...serverEn,
  // The shell: src/i18n/en-core.ts
  ...core,
  // Shell
  "shell.findProject": "Find a project",
  "shell.switchProject": "Switch project",
  "shell.projectsUnread": "Couldn't read the projects.",
  "column.label": "Services",
  "column.other": "Other objects",
  "column.advanced": "Advanced",

  // Common
  "common.colon": ": ",
  "common.retry": "Try again",
  "common.clearSearch": "Clear search",
  "common.clearFilters": "Clear filters",
  "common.searchedFor": (query: string) => `Searched for “${query}”.`,
  "common.all": "All",
  "common.copy": "Copy",
  "copy.refused": "Your browser didn't allow copying",
  "copy.selected": "The text below is selected, so you can copy it yourself.",
  "copy.text": "Text to copy",
  "common.copied": "Copied",
  "common.status": "Status",
  "common.sep": ", ",
  /** Between a sentence and what follows it, such as a link. */
  "common.dot": ", ",
  "common.gap": " ",
  /** Whole sentences, one after another. */
  /** What changed, each a phrase that can stand alone. */
  "common.changes": (changes: string[]) =>
    changes
      .map((change, i) =>
        i > 0 ? change.replace(/^[A-Z](?=[a-z])/, (c) => c.toLowerCase()) : change,
      )
      .join(", "),
  "common.clauses": (clauses: string[]) => clauses.join(", "),
  "common.sentences": (sentences: (string | undefined)[]) => sentences.filter(Boolean).join(" "),
  "common.list": (items: string[]) => new Intl.ListFormat("en").format(items),
  "common.more": (n: number) => `${n} more`,
  "common.domains": "Domains",
  "common.newTab": "(opens in a new tab)",
  "common.managedBy": (tool: string) => `Managed by ${tool}`,
  "common.managedByDetail": (tool: string) =>
    `Changes made outside ${tool} are overwritten on its next sync or upgrade.`,

  // Problem
  "problem.whatToDo": "What to do",
  "problem.raw": "Raw error",
  "problem.code": "HTTP status",
  "problem.reason": "Reason",
  "problem.message": "Message",
  "problem.title.bad-request": "The request isn't valid",
  "problem.title.unauthenticated": "You aren't signed in",
  "problem.title.signed-out": "You are signed out",
  "problem.title.forbidden": "You don't have permission",
  "problem.title.quota-exceeded": "This would go over the project's limit",
  "problem.title.policy-denied": "A policy in the cluster refused this",
  "problem.title.not-found": "This object doesn't exist",
  "problem.title.log-unavailable": "The log isn't available",
  "problem.title.conflict": "It conflicts with how things are now",
  "problem.title.already-exists": "It already exists",
  "problem.title.expired": "What was asked for has expired",
  "problem.title.changed": "It changed after you reviewed it",
  "problem.title.managed": "Another tool manages it",
  "problem.title.system-namespace": "This name is reserved",
  "problem.title.invalid": "The cluster rejected the change",
  "problem.title.refused": "Can't make this change",
  "problem.title.too-many-requests": "The cluster is busy",
  "problem.title.unavailable": "Can't reach the cluster",
  "problem.title.internal": "Something went wrong in Zeabur OSS",
  "problem.title.cluster-error": "The cluster couldn't complete the request",
  // What to do about each kind of problem: src/i18n/en-fixes.ts
  ...fixes,
  "problem.detail": "Message from Zeabur OSS",
  "problem.about": "What this kind of problem means",
  "problem.retryAfter": (s: number) => `The cluster asked to wait ${waitEn(s)}.`,
  // A problem type's page (/problems/{kind})
  "problemPage.label": "Problem type",
  "problemPage.rule": "The rule",
  "problemPage.kubernetes": "In the Kubernetes documentation",
  "problemPage.rule.bad-request":
    "Zeabur OSS checks each request before it reaches the cluster. If the requested change is incomplete or the format is wrong, the request is refused and nothing is written.",
  "problemPage.rule.unauthenticated":
    "Every request reaches the cluster with your own sign-in. When the cluster no longer accepts it (it expired, or was revoked), nothing can be read or changed until you sign in again.",
  "problemPage.rule.signed-out":
    "Your session ended, so Zeabur OSS can't act for you in the cluster. Nothing is read or changed until you sign in again.",
  "problemPage.rule.forbidden":
    "The cluster uses RBAC rules to decide who can read or change which kinds of objects in which projects. Zeabur OSS acts only with your own permissions, so it can't do what they don't allow.",
  "problemPage.rule.quota-exceeded":
    "A project can have limits on what all its services may reserve together: CPU, memory, the number of replicas or objects. The cluster refuses a change that would go over them, whatever your permissions.",
  "problemPage.rule.policy-denied":
    "A cluster can check every change against policies of its own, run by an admission webhook or a policy engine. When one refuses a change, its own words say why. Your permissions don't change its answer.",
  "problemPage.rule.not-found":
    "This item is no longer in the cluster. It may have been deleted or renamed. Go back to the list to see what's there now.",
  "problemPage.rule.log-unavailable":
    "The cluster keeps the logs of a container's current run and the run before, and only while the replica exists. A log that was never written, or whose replica is gone, can't be read.",
  "problemPage.rule.conflict":
    "The cluster or Zeabur OSS refuses a request that conflicts with the current state, such as removing something that's still in use. The details explain the conflict.",
  "problemPage.rule.already-exists":
    "A create never replaces what is there. When an object with the same name already exists, the cluster refuses the create, and nothing is written.",
  "problemPage.rule.expired":
    "The cluster keeps the changes a watch or a long list reads from only for a while. When what was asked for is older than that, it has expired; asking again starts from now.",
  "problemPage.rule.changed":
    "Zeabur OSS writes a change only onto the version you reviewed. If someone, or a tool such as a deploy tool or an autoscaler, changed the object after that, nothing is written, so no one's change is lost.",
  "problemPage.rule.managed":
    "Another tool (Helm, Argo CD, or Flux) manages this object and puts its own version back at its next sync or upgrade. A change made here would be undone, so Zeabur OSS refuses it.",
  "problemPage.rule.system-namespace":
    "Kubernetes keeps names starting with kube- (kube-system, kube-public, kube-node-lease) for its own components, and Zeabur OSS keeps its own namespaces such as zeabur-s3-destinations. They can't become projects.",
  "problemPage.rule.invalid":
    "The cluster checks each object against its schema and rules before it stores it. It refused this one, and named the fields that aren't valid.",
  "problemPage.rule.refused":
    "Zeabur OSS checks each change before sending it to the cluster. This change can't be made as requested, so it wasn't sent. The details say why and what to do instead.",
  "problemPage.rule.too-many-requests":
    "The cluster limits how many requests it serves at once, so it stays responsive. It turned this one away for now; nothing was changed.",
  "problemPage.rule.unavailable":
    "Can't reach the cluster's API server. It may be down, restarting, or unreachable from where Zeabur OSS runs.",
  "problemPage.rule.internal":
    "Something failed in Zeabur OSS itself, not in the cluster. The details say what is known about it.",
  "problemPage.rule.cluster-error":
    "A part of the cluster failed while it handled the request, for example an admission webhook with no running replica. The problem is in the cluster, not in Zeabur OSS. The details quote the cluster's message.",
  "refused.rights": "You don't have permission to do this.",
  "refused.rightsFor": (what: string) => `${what} needs more permissions.`,
  "refused.ask": "Ask a cluster administrator.",
  "refused.details": "Details",
  "refused.missing": "Missing permissions",
  "refused.see": (what: string) => `Viewing ${what}`,
  "refused.page": (what: string) => `You can't see ${what}`,
  "refused.secrets": "secrets",
  "refused.config": "config files",
  "refused.disks": "disks",
  "refused.addresses": "private addresses",
  "refused.domains": "public domains",
  "refused.connections": "connection rules",
  "refused.services": "services",
  "refused.jobs": "tasks",
  "refused.scheduled": "scheduled tasks",
  "refused.replicas": "replicas",
  "refused.availability": "replica availability rules",
  "refused.classes": "storage classes",
  "refused.events": "events",
  "refused.checks": "security reports",
  "refused.backups": "backups",
  "refused.schedules": "backup schedules",
  "refused.restores": "restore history",
  "refused.buckets": "buckets",
  "refused.other": "other data",
  "refused.membership": "the projects that services belong to",
  "refused.servers": "servers",
  "refused.setupLinks": "setup links",
  "refused.componentSettings": "cluster component settings",
  "refused.some": "Some of this page",
  "refused.terminal": "Opening a terminal",
  "refused.reveal": "Showing secret values",
  "refused.listThese": "Listing these",
  "refused.unanswered": (engines: string[], names: string[]) => {
    const list = new Intl.ListFormat("en")
    const who = names.length
      ? ` ${list.format(names)} ${names.length > 1 ? "aren't" : "isn't"} answering.`
      : ""
    return `${list.format(engines)} databases may be missing here.${who} This page keeps trying.`
  },
  "unusable.line": "Couldn't read some objects, so they aren't shown.",
  // Status words
  "status.ready": "Running",
  "status.rollingOut": "Rolling out",
  "status.failing": "Failing",
  "status.degraded": "Degraded",
  "status.scheduled": "Scheduled",
  "status.paused": "Paused",
  "status.rolloutStuck": "Rollout stuck",
  "status.notReady": "Not ready for over 10 minutes",
  "status.failed": "Failed",
  "status.building": "Building",
  "status.waitingUpload": "Waiting for upload",
  "status.scaledToZero": "Scaled to 0",
  "status.completed": "Completed",
  "status.unknown": "Unknown",
  "status.lastExit": (code: number, ago: string) =>
    ago ? `last exit ${code}, ${ago}` : `last exit ${code}`,
  // A failing pod's reason
  "reason.crashing": "Keeps crashing",
  "reason.runFailed": "Run failed",
  "reason.outOfMemory": "Out of memory",
  "reason.imagePull": "Can't download image",
  "reason.buildFailed": "Build failed",
  "reason.imageName": "Image name is wrong",
  "reason.configMissing": "Missing config",
  "reason.cantStart": "Can't start",
  "reason.waitingForRoom": "Waiting for room",
  "reason.starting": "Starting",
  "reason.evicted": "Removed from its server",
  "reason.releaseStuck": "Rollout stuck",
  "reason.gaveUp": "Stopped retrying",
  "reason.security": "Blocked by security settings",
  "phase.Running": "Running",
  "phase.Progressing": "Progressing",
  "phase.Degraded": "Degraded",
  "phase.Paused": "Paused",
  "phase.Suspended": "Suspended",
  "phase.Completed": "Completed",
  "phase.Failed": "Failed",
  "phase.Unknown": "Unknown",

  // Roles

  // Metrics
  "metric.restarts": "Restarts",
  "metric.warnings": "Warnings",
  "metric.services": "Services",

  "home.title": "Home",
  "home.status": "Status",
  "home.allProjects": (n: number) => `All ${plural(n, "project", "projects")}`,
  "home.warningsHour": "Warnings, 1 h",
  "home.noEventsPermission": "You don't have permission to list the cluster's events.",
  "home.noServices": "No services yet",

  // Zeabur's own updates
  "update.securityBadge": "Security update",
  "update.out": (product: string, version: string) => `${product} ${version} is out`,
  "update.security": (product: string, version: string) =>
    `${product} ${version} has known security problems`,
  "update.fixedIn": (versions: string) => `Fixed in ${versions}.`,
  "update.notes": "Release notes",
  "update.notesOf": (version: string) => `v${version} release notes`,
  "update.guide": "How to upgrade",
  "update.guideFull": "Full upgrade guide",
  "update.current": (version: string) => `You have v${version}.`,
  "update.upToDate": "Up to date",
  "update.download": "Download",
  "update.how.helm": "Run helm upgrade with the new chart version.",
  "update.how.argoCd": "Change the chart version in your Argo CD Application.",
  "update.how.flux": "Change the chart version in your Flux HelmRelease.",
  "update.how.zeaburctl": "Update zeaburctl and run zeaburctl ui again.",

  // Cluster
  "cluster.title": "Cluster",
  "cluster.tabs": "Cluster pages",
  "cluster.overview": "Overview",
  "clusterEvents.title": "Events",
  "clusterEvents.what": "the cluster's events",
  "clusterEvents.anyProject": "All projects",
  "clusterEvents.project": "Project",
  "clusterEvents.server": "Server",
  "clusterEvents.servers": "Servers",
  "clusterEvents.times": (n: number) => `${n} times`,
  "clusterEvents.partialWarnings": "No warnings in the events that were read",
  "clusterEvents.noneRead": "None of the events that were read match",
  "clusterEvents.filter": "Search services and messages",
  "clusterEvents.noMatch": "No events match",
  "clusterEvents.kept": "Kubernetes keeps events for about one hour.",
  "clusterEvents.newest": (shown: number, total: number) =>
    `Showing the newest ${shown} of ${total} events. Narrow the filters to find older ones.`,
  "clusterEvents.partial": "This read stopped at 5,000 events. For one service, open its Overview.",
  "cluster.settings": "Settings",
  "cluster.github": "GitHub",
  "cluster.endOfLife": "End of life",
  "cluster.endOfLifeOn": (date: string) => `End of life ${date}`,
  "cluster.skewBadge": "Unsupported server version",
  "cluster.upgrading": "Upgrading",
  "cluster.available": (version: string) => `${version} available`,
  "cluster.patch": (version: string) => `Patch ${version}`,
  "cluster.nextMinor": (version: string) => `Next minor ${version}`,
  "cluster.allClear": "Nothing needs attention.",
  "cluster.more": (n: number) => `${n} more`,
  "cluster.fewer": "Show less",
  "cluster.attEolSoon": (minor: string, date: string) =>
    `Kubernetes ${minor} reaches end of life on ${date}`,
  "cluster.attEolPast": (minor: string, date: string) =>
    `Kubernetes ${minor} reached end of life on ${date}`,
  "cluster.attEolOld": (minor: string) => `Kubernetes ${minor} is past end of life`,
  "cluster.attSkew": (node: string, version: string) =>
    `${node} runs kubelet ${version}, outside the supported version skew`,
  "cluster.attComponent": (name: string, version: string, tested: string) =>
    `${name} ${version} is older than the tested ${tested}`,
  "cluster.attEol.why": "It no longer gets security fixes.",
  "cluster.attEolSoon.why": "After that it gets no security fixes.",
  "cluster.attEol.fix": "Upgrade to a supported minor version.",
  "cluster.attSkewMany": (n: number) =>
    `${n} servers run a kubelet outside the supported version skew`,
  "cluster.attSkew.why": "Kubernetes doesn't support this combination of versions.",
  "cluster.attSkew.fix": "Use a kubelet of the same minor version as the control plane.",
  "cluster.attComponents": (n: number) => `${n} components are older than the tested versions`,
  "cluster.attComponent.why": "It still runs, but Zeabur OSS was tested with a newer version.",
  "cluster.attComponent.fix": "Upgrade it under Components.",
  "cluster.versionOf": (version: string, tested: string) => `${version}, tested ${tested}`,
  "cluster.showMembers": (n: number) => `Show all ${n}`,
  "cluster.notChecked": "Cluster status is out of date. Refresh to see current problems.",
  "cluster.readDenied": (source: string) => `${source} (permission denied)`,
  "cluster.whatProblems": "cluster problems",
  "cluster.partlyChecked": (sources: string) =>
    `Couldn't read ${sources}, so related problems aren't listed yet. Refresh to try again.`,
  "cluster.cannotCheck": "Can't check because the cluster can't be reached.",
  "cluster.notRead": "Not read because the cluster can't be reached.",
  "cluster.apiServer": "Kubernetes API",
  "cluster.whatApiServer": "Checking the API server's readiness",
  "cluster.apiReady": "Ready",
  "cluster.apiFailing": (n: number) => plural(n, "check failing", "checks failing"),
  "cluster.apiCheckFailed": "failed",
  "cluster.apiUnknown": "Couldn't read whether the API server is ready. Refresh to try again.",
  "cluster.apiCovers": (n: number) =>
    `${plural(n, "readiness check", "readiness checks")} on the API server that answered. If the cluster has more than one API server, the others aren't shown here.`,
  "cluster.apiLeases":
    "The scheduler and controller manager are checked separately: each is running if its lease was renewed recently.",
  "cluster.apiNotCovered": "The scheduler and controller manager aren't checked here.",
  "cluster.leaseRenewed": "Running, lease renewed",
  "cluster.leaseMissing": "Never renewed",
  "cluster.leaseStale": "Stopped renewing, last renewed",
  "node.diskDocs": "How to free space",
  "node.diskDocsAnchor": "common-failures",
  "node.cordoned": (n: number, node: string) =>
    n === 1 ? `${node} is in maintenance` : `${n} servers are in maintenance`,
  "node.cordoned.why": "No new replicas are placed there. The running ones stay.",
  "node.cordoned.fix": "When the work is done, end the maintenance on the server's page.",
  "node.wrong": (n: number, node: string) =>
    n === 1 ? `${node} needs attention` : `${n} servers need attention`,
  "node.noRoom": (n: number, node: string) =>
    `${n === 1 ? node + " has" : n + " servers have"} little unreserved capacity`,
  "node.noRoom.fix": "Reduce what services reserve or add a server to make room for new replicas.",
  "node.facts": (facts: string[]) => `${capital(listEn(facts))}.`,
  "node.also": (facts: string[]) => `Also, ${listEn(facts)}.`,
  "node.words": (words: string[]) =>
    capital(
      words
        .join(", ")
        .toLowerCase()
        .replace(/\bcpu\b/g, "CPU"),
    ),
  "node.view": (node: string) => `View ${node}`,
  "node.notFound": (node: string) => `The cluster has no server named ${node}.`,
  "addServer.title": "Add server",
  "addServer.waiting": "Waiting for the new server to join",
  "addServer.starting": (name: string) => `${name} has joined and is starting`,
  "addServer.joined": (name: string) => `${name} has joined the cluster`,
  "addServer.done": "Done",
  "addServer.kubesolo":
    "KubeSolo runs on a single server. To use more servers, set up a K3s or RKE2 cluster and move your services to it.",
  "addServer.provider":
    "Add the server with the tool that set up this cluster. If a cloud provider runs the cluster, add a server in the provider's console. The new server shows here once it joins.",
  "addServer.way": "How to add it",
  "addServer.way.commands": "Run commands",
  "addServer.way.agent": "AI agent",
  "addServer.way.other": "Not set up by Zeatend",
  "addServer.other": (distribution: string) =>
    `If you didn't set up this cluster with Zeatend, follow ${distribution}'s own steps. The new server shows here once it joins.`,
  "addServer.other.docs": (distribution: string) => `Add a server to ${distribution}`,
  "addServer.prepare": "Prepare the new server",
  "addServer.near": "Use the same provider and region as your other servers",
  "addServer.near.why": "Servers that are far apart make the cluster slow.",
  "addServer.ports": "Open these ports between the servers",
  "addServer.ports.toServers": (server: string, ports: string) => `To ${server}: ${ports}`,
  "addServer.ports.toManagers": (ports: string) =>
    `To each server that manages the cluster, the new one included: ${ports}`,
  "addServer.ports.everyNode": (ports: string) => `Between all servers: ${ports}`,
  "addServer.ports.managers": (ports: string) =>
    `Between the servers that manage the cluster: ${ports}`,
  "addServer.ports.overlay": (port: string) => `Don't open ${port} to the internet`,
  "addServer.existing": (server: string) => `SSH address of ${server}`,
  "addServer.addressUse": "Used only to fill in the text below. The address isn't saved.",
  "addServer.next": "SSH address of the new server",
  "addServer.badAddress":
    "Enter an address such as root@203.0.113.20, or a name from your SSH config",
  "addServer.role": "What it is for",
  "addServer.role.worker": "Run services",
  "addServer.role.worker.hint": "Right for most cases.",
  "addServer.role.server": "Run services and manage the cluster",
  "addServer.role.server.hint":
    "With three of these, the cluster can still start and move services when one goes down.",
  "addServer.etcd": "Move the cluster's data to etcd first",
  "addServer.etcd.why":
    "This cluster keeps its data in SQLite, so only one server can manage it. The move can't be undone, so back up first.",
  "addServer.etcd.docs": "How to move it",
  "addServer.etcd.anchor": "add-k3s-servers",
  "addServer.prompt": "Paste into Claude Code or Codex",
  "addServer.prompt.where": "Run it on a computer that can reach both servers over SSH.",
  "addServer.run": "Run these on your computer",
  "addServer.install": "Install Zeatend on the new server",
  "addServer.install.note": (server: string, arch: string) =>
    `This copies the same version from ${server}. The new server's processor architecture must also be ${arch}.`,
  "addServer.install.docs": "Different processor architecture? Download Zeatend instead",
  "addServer.send": "Send the join settings",
  "addServer.send.note":
    "The settings hold a token. They go straight to the new server and don't show on the screen.",
  "addServer.join": "Check, then join",
  "addServer.join.note":
    "The first command only checks the ports and the system. Run the second one if nothing failed.",
  "addServer.size": (cores: string, memory: string) =>
    `${cores} ${cores === "1" ? "core" : "cores"} and ${memory} of memory`,
  "addServer.after": "What comes next",
  "addServer.revoke": "Revoke the join token",
  "addServer.revoke.how":
    "Run the revoke command that step 2 printed. If you don't, the token expires after 1 hour.",
  "addServer.stay": "Running services stay where they are",
  "addServer.stay.how": (name: string) =>
    `New replicas can use ${name}. Replicas may also move there when you restart a service.`,
  "addServer.loss": "Keep services running if a server fails",
  "addServer.loss.how":
    "To lower the risk, run at least 2 replicas on different servers and keep a copy of the disk on another server.",
  "server.noNew": "No new replicas are placed here",
  "server.kept": "The running ones stay.",
  "server.leaving": (n: number) =>
    `${plural(n, "replica is", "replicas are")} still leaving this server.`,
  "server.lastReported": "Usage shows the last measurements this server reported.",
  "server.placed": "Services assigned to this server",
  "server.services": "Running services",
  "server.services.ownProjects": "Only services from projects you can open are shown.",
  "server.services.partial":
    "The replica list hit the read limit. Open a project to see its services.",
  "server.services.components": "Cluster components",
  "server.services.close": "Close to the limit",
  "server.services.limits": "Change resource limits",
  "server.services.mayRestart": (names: string) => `Replicas of ${names} restart on every server.`,
  "server.services.elsewhere": (names: string) =>
    `This also restarts replicas of ${names} on other servers.`,
  "server.services.unknown": (names: string) =>
    `No restart result came back for ${names}. Open Deployments, and try again if no new restart is listed.`,
  "server.replicasOf": (here: number, total: number) => `${here} / ${total}`,
  "server.replicasHere": (here: number, total: number) =>
    `${here} of ${plural(total, "replica", "replicas")} on this server`,
  "server.settings": "Settings",
  "server.settings.edit": (setting: string) => `Edit: ${setting}`,
  "reserve.who": "Who can use it",
  "reserve.title": (node: string) => `Who can use ${node}`,
  "reserve.review": (node: string) => `Changes to ${node}`,
  "reserve.all": "All services",
  "reserve.all.hint": "New replicas of any service can start here.",
  "reserve.chosen": "Only chosen services",
  "reserve.chosen.hint": "Other services don't start here.",
  "reserve.builds": "Only for builds",
  "reserve.builds.hint":
    "New builds of every project run here, and services don't start here. If this server is down or removed, builds wait for a server that takes them.",
  "reserve.builds.waiting":
    "Builds are waiting for a server. Choose “Only for builds” to run them here, or “All services” to let them run on any server.",
  "reserve.builds.waiting.one":
    "Builds are waiting for a server. Choose “All services” to run them here.",
  "reserve.builds.architecture": (own: string, others: string[]) =>
    `Images built here are for ${own}, so they can't run on your ${others.join(" or ")} servers.`,
  "reserve.builds.here": "Services still running here",
  "reserve.builds.here.why":
    "They keep running until their next restart or deployment, then start on another server. The review names any whose disk is only here.",
  "reserve.builds.move": (node: string) => `Builds move to ${node}`,
  "reserve.builds.anywhere": "Builds can run on any server again",
  "reserve.builds.cache":
    "Each project's builds move after 10 minutes without a build. The next one starts without a cache and takes longer.",
  "reserve.builds.open": (node: string) =>
    `Services can start on ${node} again, and nothing restarts.`,
  "reserve.builds.quiet": (node: string) => `Nothing restarts. Services can't start on ${node}.`,
  "reserve.builds.stranded": (node: string) =>
    `The disk is only on ${node}. Move the data to another server first, or keep this server for chosen services.`,
  "reserve.builds.disksUnread": (node: string) =>
    `A service can't start again if its disk is only on ${node}.`,
  "reserve.stays": "Services you don't choose keep the replicas that already run here.",
  "reserve.for": (services: string[]) =>
    `Reserved for ${new Intl.ListFormat("en").format(services)}`,
  "reserve.nobody": "Reserved, with no service chosen yet",
  "reserve.services": "Services that can use it",
  "reserve.selectAll": "Select all",
  "reserve.clearAll": "Clear all",
  "reserve.services.none": "No services chosen. Search above to add one.",
  "reserve.here": "running here",
  "reserve.add": "Add a service",
  "reserve.add.empty": "No service has this name.",
  "reserve.fixed.tool": (tool: string) =>
    `${tool} manages this service, so change this setting in ${tool}.`,
  "reserve.fixed.owner": (kind: string, name: string) =>
    `${kind} ${name} manages this service, so you can't change this setting here.`,
  "reserve.fixed.everywhere": "Its own settings let it run on every server.",
  "reserve.limited": "Another tool limits which services can use it",
  "reserve.limited.hint":
    "Another tool also restricts this server, and its settings stay in place. Services you choose are exempt from these restrictions. If you choose “All services,” only services whose own settings allow them to start here can do so.",
  "reserve.others": "Another tool set these preferences on this server, and they stay in place.",
  "reserve.open": (node: string) =>
    `${node} is no longer reserved, and nothing restarts. A service set to run only on ${node} stays that way.`,
  "reserve.quiet": (node: string) =>
    `Nothing restarts. Services you didn't choose can't start on ${node}.`,
  "reserve.leftOut": (n: number) =>
    n === 1 ? "1 service can no longer use it" : `${n} services can no longer use it`,
  "reserve.leftOut.why": (node: string) =>
    `Their replicas are replaced now, and the new ones can't start on ${node}.`,
  "reserve.stranded": (n: number) =>
    n === 1 ? "1 service stops and can't start again" : `${n} services stop and can't start again`,
  "reserve.stranded.why": (node: string) =>
    `The disk is only on ${node}. Choose the service again to bring it back.`,
  "reserve.strandedLater": (n: number) =>
    n === 1
      ? "1 service can't start again after its next restart"
      : `${n} services can't start again after their next restart`,
  "reserve.strandedLater.why": (node: string) =>
    `The disk is only on ${node}. Choose the service to prevent this.`,
  "reserve.disksUnread": "Couldn't read the disks",
  "reserve.disksUnread.why": (node: string) =>
    `A service you don't choose can't start again if its disk is only on ${node}.`,
  "reserve.stops": (n: number) =>
    n === 1 ? "1 service stops for a short time" : `${n} services stop for a short time`,
  "reserve.stops.why": "No other replica takes over until a new one is ready.",
  "reserve.replaced": (n: number) =>
    n === 1 ? "1 service gets new replicas" : `${n} services get new replicas`,
  "reserve.replaced.why": "They keep running while their replicas are replaced.",
  "reserve.still": (n: number) =>
    n === 1 ? "1 other service can still use it" : `${n} other services can still use it`,
  "reserve.still.why": "Their own settings allow this server.",
  "reserve.system": "System parts on this server are affected",
  "reserve.system.why": (node: string) =>
    `They keep running, but can't start on ${node} again after an update or a restart. Then sites whose domain points to this server, metrics, or disks can stop working.`,
  "labels.title": "Labels",
  "labels.none": "No labels. Services can choose servers by label.",
  "labels.of": (node: string) => `Labels for ${node}`,
  "labels.lead":
    "Services can choose servers by label. Changing a label doesn't move running replicas.",
  "labels.elsewhere": "Labels on other servers",
  "labels.addOne": (label: string) => `Add ${label}`,
  "labels.key": "Name",
  "labels.value": "Value (optional)",
  "labels.keyOf": (n: number) => `Name of label ${n}`,
  "labels.valueOf": (n: number) => `Value of label ${n}`,
  "labels.remove": (n: number) => `Remove label ${n}`,
  "labels.example": "For an SSD server, use disk as the name and ssd as the value.",
  "labels.add": "Add a label",
  "labels.save": "Save labels",
  "labels.problem.key":
    "Use letters, digits, -, _ or ., and start and end with a letter or digit. A domain can come first, as in example.com/disk.",
  "labels.problem.value":
    "Use up to 63 letters, digits, -, _ or ., and start and end with a letter or digit.",
  "labels.problem.twice": "Another label already has this name.",
  "labels.problem.system":
    "The system manages the labels under this domain. You can't change them here.",
  "node.yamlOf": (node: string) => `YAML of ${node}`,
  "node.address": "Internal address",
  "node.system": "System",
  "node.state": "Status",
  "node.purpose": "Role",
  "node.kubernetes": (version: string) => `Kubernetes ${version}`,
  "node.version": "Kubernetes version",
  "node.os": "Operating system",
  "node.managesCluster": "Manages the cluster",
  "node.restricted": "Only for chosen services",
  "node.notRead": "Not read",
  "node.replicasNotRead": "Replicas not read",
  "node.cpuOf": (amount: string, whole: string) =>
    `${amount} of ${whole} ${whole === "1" ? "core" : "cores"}`,
  "node.bytesOf": (amount: string, whole: string) => `${amount} of ${whole}`,
  "node.atMost": (n: number) => `At most ${n}`,
  "node.reservedRoom": "Reserved",
  "node.left": (amount: string) => `${amount} left to reserve`,
  "node.reservedRoom.note": "A new replica needs room for both its CPU and its memory requests.",
  "node.word.ok": "Running",
  "node.word.noRoom": (resource: string, percent: number | undefined) =>
    percent === undefined ? `High ${resource} reservations` : `${resource} ${percent}% reserved`,
  "unreachable.title": (name: string) => `Can't reach ${name}`,
  "unreachable.zeabur": "Zeabur OSS didn't respond",
  "unreachable.lastHeard": "Last answered",
  "unreachable.retrying": "Trying again…",
  "unreachable.every": "Retrying every 15 seconds.",
  "cluster.noProjects": "No projects yet",
  "cluster.openProjects": "Open projects",
  "cluster.nodes": "Servers",
  "cluster.serverCount": (n: number) => plural(n, "server", "servers"),
  "cluster.memoryUsed": (used: string, whole: string) => `${used} of ${whole} memory used`,
  "cluster.serversView": "Show servers as",
  "cluster.viewCards": "Cards",
  "cluster.viewList": "List",
  "cluster.oneServer": "This is the only server. All services stop when it goes down.",
  "cluster.cpu": "CPU",
  "cluster.memory": "Memory",
  "cluster.disk": "Disk",
  "cluster.usedOf": (used: string, whole: string) => `${used} of ${whole} used`,
  "cluster.reservedShare": (share: string) => `${share} reserved`,
  "cluster.diskState.not-installed": "Disk usage isn't shown: there is no metrics store.",
  "cluster.diskState.refused": "Couldn't read disk usage: the metrics store refused access.",
  "cluster.diskState.failed": "Couldn't read disk usage: the metrics store didn't respond.",
  "cluster.diskState.not-collected":
    "Disk usage isn't shown: the metrics store has no node-exporter filesystem metrics for these servers.",
  "cluster.sortNodes": "Sort servers",
  "cluster.sortWorst": "Worst first",
  "cluster.sortName": "Name",
  "cluster.filterNodes": "Filter servers",
  "cluster.noNodeMatch": (query: string) => `No servers match “${query}”`,
  "node.word.notReady": "Not ready",
  "node.memory.pressure": "Out of memory: the kubelet is stopping replicas to free memory.",
  "node.word.memoryPressure": "Out of memory",
  "node.word.diskPressure": "Out of disk",
  "node.word.pidPressure": "Near the process limit",
  "node.word.networkUnavailable": "No network",
  "node.word.memoryFull": "Memory nearly full",
  "node.word.diskFull": "Disk nearly full",
  "node.word.cordoned": "In maintenance",
  "node.word.maintenance": "In maintenance",
  "node.word.draining": "Moving replicas off",
  "node.drainingLeft": (n: number) => `Moving replicas off, ${n} left`,
  "node.maintenance": (n: number, node: string) =>
    n === 1 ? `${node} is in maintenance` : `${n} servers are in maintenance`,
  "node.maintenance.why": "Only the services that run on every server are left.",
  "node.maintenance.off": "You can turn the server off or remove it.",
  "node.maintenance.fix": "When the work is done, end the maintenance on the server's page.",
  "node.draining": (n: number, node: string) =>
    n === 1 ? `Replicas are moving off ${node}` : `Replicas are moving off ${n} servers`,
  "node.draining.why": "If a replica finds no other server, the server's page says why.",
  "node.draining.fix": "If they stop moving, select Move replicas in the server's menu again.",
  "cluster.cores": (n: string) => `${n} ${n === "1" ? "core" : "cores"}`,
  "cluster.used": (used: string) => `${used} used`,
  "cluster.limits": (limits: string) => `${limits} maximum`,
  "cluster.pods": "Replicas",
  "cluster.skewMixed": "Supported, though its minor version differs from the control plane's.",
  "cluster.skewUnsupported":
    "Unsupported: newer than the control plane, or more than 3 minor versions older.",
  "cluster.noMetrics": "Install metrics-server to see usage.",
  "cluster.metricsUnavailable": "metrics-server didn't respond.",
  "cluster.partialPods": (n: number) => `Reserved amounts count the first ${n} replicas only.`,
  "cluster.newerThanTested": "Newer than tested",
  "cluster.sourceK3s": "K3s",
  "cluster.sourceRke2": "RKE2",
  "cluster.sourceZeabur": "Zeabur OSS",
  "cluster.sourceHelmChart": "HelmChart",
  "cluster.sourceHelm": "Helm",
  "cluster.sourceOther": "—",
  "cluster.roleReadsSecrets":
    "This role can read every secret in the cluster: passwords, keys, and tokens. Grant it only to someone you would trust as a cluster administrator.",
  "cluster.roleUnread": "Couldn't load the ClusterRole.",
  "cluster.copyRole": "Copy ClusterRole",
  "cluster.whatProjects": "the projects",
  "cluster.whatNodes": "the servers",
  "cluster.whatRequests": "what replicas reserve",
  "cluster.whatUpgrades": "the upgrade plans",
  "cluster.whatUsage": "server usage",
  "cluster.whatComponents": "the installed components",
  "clusterUsage.title": "Project usage",
  "clusterUsage.share": "Share of the whole cluster",
  "clusterUsage.resource": "Resource",
  "clusterUsage.free": "Not in use",
  "clusterUsage.notReserved": "Not reserved",
  "clusterUsage.servicesOf": (project: string) => `Services of ${project}`,
  "clusterUsage.namespacesOf": (group: string) => `Namespaces: ${group}`,
  "clusterUsage.nothingRunning": "No replicas are running.",
  "clusterUsage.others": "Other namespaces",
  "clusterUsage.namespaces": "Namespaces",
  "clusterUsage.system": "System and components",
  "clusterUsage.pods": (n: number) => plural(n, "replica", "replicas"),
  "clusterUsage.notMeasured": (n: number) => `${n} not measured yet`,
  "clusterUsage.reserved": (amount: string) => `${amount} reserved`,
  "clusterUsage.noServices": "No service in this project has usage to show.",
  "clusterUsage.servicesUnreadable": "Couldn't read this project's services.",
  "clusterUsage.unknown.not-installed":
    "The rows show reservations. Install metrics-server to see actual usage.",
  "clusterUsage.unknown.failed":
    "The rows show reservations because metrics-server didn't respond. Refresh to retry the usage query.",
  "clusterUsage.unknown.refused": "The rows show what replicas reserve.",
  "clusterUsage.whatUsage": "what replicas use",
  "clusterUsage.whatPods": "what each namespace uses",
  "clusterUsage.whatProjects": "which namespaces are projects",
  "maint.actions": (node: string) => `Actions for ${node}`,
  "maint.yaml": "View YAML",
  "maint.maintain": "Maintain",
  "maint.title.maintain": (node: string) => `Maintain ${node}`,
  "maint.lead.maintain":
    "The server gets no new replicas during maintenance. End the maintenance when the work is done.",
  "maint.choice": "What happens to the replicas",
  "maint.keep": "Keep the replicas",
  "maint.keep.hint":
    "For a restart. The replicas stop while the server is off and start again with it.",
  "maint.keep.already": "The server is already in maintenance, and the replicas left on it stay.",
  "maint.move": "Move the replicas to other servers",
  "maint.move.hint":
    "For a longer stop, or before you remove the server. A service with one replica stops for a short time.",
  "maint.move.noServer": "No other server takes new replicas now.",
  "maint.move.notRead": "Couldn't read the other servers, so the replicas can't move yet.",
  "maint.move.noTerminal":
    "The move runs in the kubectl terminal, which you can't use in this cluster.",
  "maint.move.run": "Move replicas",
  "maint.move.allowFirst": "Allow the deletions above first",
  "maint.move.first": "Move replicas first",
  "maint.start": "Start maintenance",
  "maint.end": "End maintenance",
  "maint.title.end": (node: string) => `End the maintenance of ${node}`,
  "maint.lead.end": (node: string) =>
    `${node} takes new replicas again. Replicas that moved to other servers stay there.`,
  "maint.off": "You can't deploy or change settings while the server is off",
  "maint.off.onlyNode": (node: string) =>
    `${node} is the cluster's only server. When it shuts down, every service stops and you can't open Zeabur OSS.`,
  "maint.off.lastControlPlane": (node: string) =>
    `Only ${node} manages the cluster. If it shuts down, you may not be able to open Zeabur OSS either.`,
  "maint.off.noMajority": (node: string) =>
    `More than half of the servers that manage the cluster must be running. Without ${node}, too few are left, and you may not be able to open Zeabur OSS either.`,
  "maint.off.serversNotChecked": (node: string) =>
    `If ${node} is the last control plane server, shutting it down stops deployments and access to Zeabur OSS.`,
  "maint.affects": "Services on this server",
  "maint.affects.none": "No service runs here.",
  "maint.checking": "Checking the services on this server",
  "maint.fact.localDisks": (disks: string[], node: string) =>
    `Its ${disks.length === 1 ? "disk" : "disks"} ${listEn(disks)} ${disks.length === 1 ? "is" : "are"} only on ${node}. A replica that uses ${disks.length === 1 ? "it" : "them"} can't start on another server.`,
  "maint.fact.budgets": (budgets: string[]) =>
    `None of its replicas may stop now (${budgets.length === 1 ? "PodDisruptionBudget" : "PodDisruptionBudgets"} ${listEn(budgets)}). The move waits until one may.`,
  "maint.fact.conflictingBudgets": (budgets: string[]) =>
    `It can't be moved, because more than one PodDisruptionBudget selects it (${listEn(budgets)}). Remove all but one, or the move doesn't finish.`,
  "maint.scratch": (n: number) =>
    n === 1 ? "1 service has scratch space here" : `${n} services have scratch space here`,
  "maint.scratch.why":
    "Files there are deleted when a replica moves. Until you allow the deletion, the command moves nothing. Files on disks are kept.",
  "maint.scratch.delete": "Delete this scratch space",
  "maint.unmanaged": (n: number) =>
    n === 1 ? "1 service won't start again" : `${n} services won't start again`,
  "maint.unmanaged.why": (n: number) =>
    `Nothing creates ${n === 1 ? "its replica" : "their replicas"} again after the move. Until you allow the deletion, the command moves nothing.`,
  "maint.unmanaged.delete": (n: number): string =>
    n === 1 ? "Delete this replica" : "Delete these replicas",
  "maint.others": (n: number) => plural(n, "other service", "other services"),
  "maint.dryRun": "Do a dry run",
  "maint.dryRun.hint": (maintained: boolean) =>
    `A dry run moves nothing. The terminal shows which replicas Kubernetes refuses to move, but not whether the other servers have room. To continue, choose ${maintained ? "Move replicas in the server's menu" : "Maintain"} again. Your choices are kept.`,
  "maint.waiting": "A replica waits for a server. The scheduler's reason:",
  "maint.waiting.view": "View service",
  "maint.waiting.partial":
    "The replica list hit the read limit. Before removing the server, look for replicas waiting for placement in each project.",
  "maint.command": "Runs in the kubectl terminal",
  "maint.options": "Change options",
  "maint.remove": "Remove server",
  "maint.title.remove": (node: string) => `Remove ${node}`,
  "maint.drain.ignoreDaemonsets": "Keep the services that run on every server",
  "maint.drain.timeout": "Stop waiting after (optional)",
  "maint.drain.open": "Fill in the command without running it",
  "maint.lead.remove": (node: string) =>
    `${node} leaves the cluster. The services still on it start again on other servers where they can.`,
  "maint.remove.confirm": (node: string) => `I understand the effects. Remove ${node} anyway.`,
  "maint.removed": "One step left",
  "maint.removed.lead": (node: string) =>
    `${node} has left the cluster. Uninstall Kubernetes on that server, or it will rejoin the cluster when it restarts.`,
  "maint.removed.unknown": (node: string) =>
    `${node} has left the cluster. Follow the uninstall steps for the way Kubernetes was installed on that server, or it will rejoin the cluster when it restarts.`,
  "maint.removed.zeatend": "If Zeatend set up the server",
  "maint.removed.distribution": "If you installed Kubernetes yourself",
  "maint.removed.keeps": (node: string) => `The files on its disks stay on ${node}.`,
  "maint.removed.deletes":
    "This also deletes the disks on the server. Back up any files you need first.",
  "maint.removed.done": "Done",
  "maint.warn.onlyNode": "This is the cluster's only server.",
  "maint.warn.lastControlPlane":
    "This is the last control-plane server. Without it, the cluster stops.",
  "maint.warn.fewControlPlanes": (n: number) =>
    `${n === 1 ? "1 control-plane server is" : `${n} control-plane servers are`} left after this. With fewer than three, one more failure stops the control plane.`,
  "maint.warn.serversNotChecked":
    "The server list didn't load. If this is the last control plane server, the cluster stops working without it. Refresh to try again.",
  "maint.warn.dataNotChecked":
    "The replica or disk list didn't load, so data that would be lost with this server isn't listed. Refresh to try again.",
  "maint.warn.podsLeft": (n: number) =>
    n === 1 ? "1 replica is still on this server." : `${n} replicas are still on this server.`,
  "maint.warn.localDisks": (disks: string[]) =>
    disks.length === 1
      ? `The disk ${disks[0]} is only on this machine. A service that uses it can't start on another server.`
      : `The disks ${listEn(disks)} are only on this machine. A service that uses them can't start on another server.`,

  // Projects
  "projects.title": "Projects",
  "projects.adopted": "Project",
  "projects.other": "Other services in the cluster",
  "projects.noOther": "No other services here, only system components.",
  "projects.hidden": (n: number) =>
    `You don't have permission to view ${plural(n, "more project", "more projects")}.`,
  "projects.notRead": "Couldn't read",
  "projects.partlyRead": "Couldn't read all",
  "projects.domainsNotRead": "Couldn't read its domains",
  "projects.filterOther": "Filter namespaces",
  "projects.noOtherMatch": "No other services match",
  "projects.noneDenied":
    "Ask a cluster administrator to create a project or give you access to an existing one.",
  "projects.new": "Create project",
  "projects.newBody":
    "A project keeps related services and databases together. After you create it, you can add services.",
  "projects.newName": "Name",
  "projects.newNameExample": "For example: Online Shop",
  "projects.create": "Create project",
  "projects.clusterName": "Name in the cluster",
  "projects.clusterNameHint":
    "Lowercase letters, digits, and hyphens. It is used in addresses and kubectl commands, and can't change later.",
  "projects.clusterNameIs": "Its name in the cluster is",
  "projects.clusterNameFixed": ", which can't change later.",
  "projects.clusterNameChange": "Change",
  "projects.nameUsed": (name: string) => `${name} is already in use. `,
  "projects.problem.empty": "Enter a name.",
  "projects.problem.invalid":
    "Use only lowercase letters, digits, and hyphens, and start and end with a letter or digit.",
  "projects.problem.long": "At most 63 characters.",
  "projects.problem.taken": "This name is in use. Choose another one.",
  "projects.problem.noClusterName":
    "In “Name in the cluster”, enter a name in Latin letters, such as online-shop.",
  "projects.planNew": (name: string) => `Create project ${name}`,
  "projects.showSystem": "Show system components",
  "projects.forbiddenTitle": "You don't have permission to view the project list",
  "projects.view": "View",
  "projects.viewGrid": "Cards",
  "projects.viewList": "List",
  "projects.failing": (n: number, service?: string) =>
    service
      ? `${service} has a problem`
      : n === 1
        ? "1 service has a problem"
        : `${n} services have problems`,
  "projects.notReady": (n: number, service?: string) =>
    service
      ? `${service} isn't ready`
      : n === 1
        ? "1 service isn't ready"
        : `${n} services aren't ready`,
  "projects.rolling": (n: number, service?: string) =>
    `Deploying ${service ?? plural(n, "service", "services")}`,
  "projects.running": "Running",
  "projects.state": "Status",
  "projects.lastChange": "Last change",
  "projects.useOf": (what: string, used: string, whole: string, share: string) =>
    `${what}: ${used} of ${whole}, ${share} of the cluster`,
  "projects.ofCluster": (share: string) => `${share} of the cluster`,
  "projects.sort": "Sort by",
  "projects.order.attention": "Needs attention first",
  "projects.order.changed": "Latest change first",
  "projects.order.memory": "Most memory",
  "projects.order.cpu": "Most CPU",
  "projects.order.name": "Name",
  "projects.otherAbout": "Not added yet, but you can open them to see their state and logs.",
  "projects.notAdded": "Not added",
  "outside.title": "These services aren't in Zeabur OSS yet",
  "outside.body":
    "Once added, they show on Home, and you can create services here and change the project's settings. What runs now stays as it is.",
  "outside.system": "System components",
  "outside.systemBody": "The cluster or Zeabur OSS needs them to work.",
  "outside.empty": "No services here",
  "outside.emptyBody": "Once added, you can create services here.",
  "home.otherServices": "View services already in the cluster",
  "projects.columnName": "Name",
  "projects.filter": "Search projects or domains",
  "projects.noMatch": (query: string) => `No projects match “${query}”`,

  // Project
  "project.notFound": (name: string) => `There's no project named ${name}`,
  "project.back": "Back to the project",
  "project.noRole": (name: string) => `You don't have access to ${name}`,
  "project.noRoleBody":
    "Ask a cluster administrator to assign you a role for this project on the Members page.",
  "project.sections": "Project sections",
  "project.entry.overview": "Overview",
  "project.entry.changes": "Changes",
  "project.entry.create": "Create service",
  "projectChanges.service": "Service",
  "projectChanges.allServices": "All services",
  "projectChanges.today": "Today",
  "projectChanges.yesterday": "Yesterday",
  "projectChanges.none": "No changes are recorded",
  "projectChanges.noneOf": (name?: string) =>
    `No changes are recorded for ${name ?? "this service"}`,
  "projectChanges.showAll": "Show all services",
  "projectChanges.held": "Only what the cluster still holds is shown.",
  "projectChanges.newestOnly": "Only the newest changes are shown.",
  "projectChanges.view": "View",
  "projectChanges.viewOf": (name: string) => `View the changes of ${name}`,
  "project.services": "Services",
  "project.events": "Events",
  "project.noServices": "No services yet",
  "project.noServicesBody": "Deploy your own code, or create a database or a ready-made app.",
  "project.ungrouped": "Ungrouped",
  "project.deleting": "Deleting…",
  "deletion.addedLater": "Anything added after you opened this is deleted too.",
  "deletion.services": (n: number) => plural(n, "service", "services"),
  "deletion.volumes": (n: number) => plural(n, "disk", "disks"),
  "deletion.dataDeleted": "Their data is deleted too",
  "deletion.dataDeletedOf": (s: string) => `The data of ${s} is deleted too.`,
  "deletion.dataKept": (s: string) => `The data of ${s} stays in the cluster.`,
  "deletion.dataUnknown": (s: string) =>
    `Couldn't read the storage settings for ${s}. If the disk policy is Delete, deleting the project deletes the files too. Save a copy first.`,
  "deletion.config": "Domains, variables, and secrets",
  "deletion.configHint": "You won't be able to reach the project through these domains.",
  "deletion.backUpFirst": "Back up first",
  "deletion.backUpVolume": (claim: string) => `Back up ${claim} now`,
  "deletion.toolsPods": "The kubectl terminal you opened here",
  "deletion.toolsPodsHint": "Closes with the project",
  "deletion.clusterBackup": "This project has a cluster backup",
  "deletion.lastAndWhere": (s: string) =>
    `The last one ended ${s}. A cluster administrator restores it on the cluster's backups page.`,
  "deletion.restoreWhere": "A cluster administrator restores it on the cluster's backups page",
  "deletion.s3Stays": "Backups in S3 stay",
  "deletion.backupsGo": (names: string, place: string) =>
    `Backups of ${names} are kept in ${place}, which will be deleted with the project. First, copy the backups elsewhere or move them to another S3 storage location.`,
  "deletion.backupsUnknown": (names: string) =>
    `Couldn't locate the backups for ${names}. Deleting the project also deletes backups stored inside it. Keep a copy elsewhere first.`,
  "deletion.projectBackupUnknown":
    "Some cluster backups couldn't be read. Ask the cluster admin for a restore point for this project before deleting it.",
  "deletion.staysBackups": (names: string) => `Backups of ${names} in S3 stay.`,
  "deletion.thisProject": "the project",
  "deletion.resticPassword":
    "Restoring a disk from S3 needs its restic password. The password is in a secret in this project and is deleted too, so keep a copy first.",
  "deletion.openBackups": "Open backups",
  "deletion.restoreFromS3":
    "You can use these backups later to restore a database or disk in a new project.",
  "deletion.notBackedUp": "Not backed up in the last day",
  "notify.none": "No notifications set up yet",
  "notify.noneHint": "Nobody is told when a service stops or a backup fails.",
  "notify.where": (kind: string, target: string) => `${kind} (${target})`,
  "notify.eventList": (list: string[]) => list.join(", "),
  "notify.cannotSend": (s: string) => `Can't send to ${s}`,
  "notify.waiting": "not active yet",
  "notify.again": "Edit channel",
  "notify.added": (s: string) => `Added ${s}`,
  "notify.saved": (s: string) => `Saved ${s}`,
  "notify.lacks": (s: string) => `${s} is missing`,
  "deletion.restoreSteps": "How to restore from S3",
  "deleting.gone": (title: string) => `${title} is deleted`,
  "deleting.toProjects": "Back to projects",
  "deleting.underWay":
    "Deleting this project. This usually takes a few minutes, and you can leave this page.",
  "deleting.since": (ago: string) => `Started ${ago}`,
  "deleting.left": (count: number) => `${count} ${count === 1 ? "object" : "objects"} left`,
  "deleting.slow": "Deleting this project is taking longer than usual.",
  "deleting.held": "Still cleaning up",
  "deleting.heldUnread":
    "You don't have permission to see what is still being cleaned up. Ask a cluster administrator to open this page.",
  "deleting.stuck": "If it can't finish",
  "deleting.forceHint":
    "Force delete skips the cleanup. Cloud disks and backups outside the cluster can stay behind, and you remove those yourself.",
  "deleting.force": "Force delete",
  "deleting.docs": "Why a project isn't deleted yet",
  "deleting.docsAnchor": "the-project-wont-finish-deleting",

  // Overview
  "attention.title": "Needs attention",
  "attention.ready": (ready: number, desired: number) => `${ready}/${desired} ready`,
  "attention.logsOf": (pod: string) => `Logs of ${pod}`,
  "overview.healthy": "Healthy",
  "overview.failingCount": (n: number) => `${n} failing`,
  "overview.degradedCount": (n: number) => `${n} not ready`,
  "events.show": "Show events",
  "events.warnings": "Warnings",
  "events.noWarnings": "No warnings in the last hour",
  "events.empty": "No recent events. Kubernetes keeps events for about an hour.",
  "events.label": "Events, newest first",
  "events.none": "No events in the last hour",
  "events.noneWhat": "A replica that restarts or fails a health check shows up here.",
  "events.nonePod": "No events for this replica in the last hour",
  "events.allPods": "Show all replicas",
  "events.warning": "Warning",
  "events.normal": "Normal",
  "events.forPod": "Replica",
  "events.clearPod": "Show every replica",
  "domains.https": "HTTPS configured",
  "domains.gatewayHttps": "HTTPS decided by the Gateway",

  // Services table
  "table.status": "Status",
  "table.domain": "Domain",
  "table.actions": "Actions",
  "services.search": "Search by name, image, or domain",
  "services.unhealthy": "Unhealthy",
  "services.healthy": "Healthy",
  "services.type": "Type",
  "services.allTypes": "All types",
  "services.type.domain": "With a domain",
  "services.type.internal": "Internal",
  "services.type.data": "Databases and storage",
  "services.type.jobs": "Scheduled jobs",
  "services.sortNumber": "Sort by number",
  "services.most.restarts": "Most restarts first",
  "services.most.cpu": "Most CPU first",
  "services.most.memory": "Most memory first",
  "services.least.restarts": "Fewest restarts first",
  "services.least.cpu": "Least CPU first",
  "services.least.memory": "Least memory first",
  "services.notMeasured": "Not measured",
  "services.noMatch": "No services match",
  "services.showMore": (n: number) => (n === 1 ? "Show 1 more service" : `Show ${n} more services`),
  "services.showAll": (n: number) => `Show all ${n}`,
  "services.showFewer": "Show less",
  "names.show": "Show names",
  "attention.services": (n: number) => plural(n, "service", "services"),
  "attention.eachOne": "Each one",
  "attention.more": (n: number) => `+${n}`,
  "attention.moreOf": (n: number) => `Show ${plural(n, "more service", "more services")}`,
  "events.warningsCount": (n: number) => plural(n, "warning", "warnings"),
  "domains.filter": "Filter domains",
  "domains.unreadable": (route: string) =>
    `The domains for ${route} didn't load. Open Kubernetes objects and correct the route using the error below.`,
  "domains.noMatch": "No domains match.",
  "storage.other": "Other disks",
  "storage.size": "Size",
  "storage.usedBy": "Used by",

  // Schedules
  "cron.minute": "Every minute",
  "cron.minutes": (n: number) => `Every ${n} minutes`,
  "cron.hour": (minute: number) => (minute === 0 ? "Every hour" : `Every hour at minute ${minute}`),
  "cron.hours": (n: number, minute: number) =>
    minute === 0 ? `Every ${n} hours` : `Every ${n} hours at minute ${minute}`,
  "cron.day": (times: string[]) => `Every day at ${listEn(times)}`,
  "cron.week": (days: number[], times: string[]) =>
    `Every ${listEn(days.map((d) => weekdayEn(d)))} at ${listEn(times)}`,
  "cron.weekRange": (from: number, to: number, times: string[]) =>
    `${weekdayEn(from)} to ${weekdayEn(to)} at ${listEn(times)}`,
  "cron.month": (days: number[], times: string[]) =>
    `On ${days.length === 1 ? "day" : "days"} ${listEn(days.map(String))} of every month at ${listEn(times)}`,
  "cron.zone": (words: string, zone: string) => `${words} (${zone})`,

  // Architecture
  "lane.web": "Web",
  "lane.internal": "Private services",
  "lane.workers": "Background services",
  "lane.data": "Data",
  "lane.scheduled": "Scheduled",
  "edge.declared": "Configured connection",
  "edge.inferred": "Guessed from variables",
  "edge.route": "its public domain",
  "edge.sharedSecret": (name: string) => `both read the secret ${name}`,
  "edge.sharedConfig": (name: string) => `both read the config file ${name}`,
  "edge.shared": (kind: string, name: string) => `both read ${kind} ${name}`,
  "edge.env": (variable: string) => `named in the variable ${variable}`,
  "edge.reasons": (phrases: string[]) => sentenceCase(phrases.join(", ")),
  "canvas.zoomIn": "Zoom in",
  "canvas.zoomOut": "Zoom out",
  "canvas.fit": "Fit to screen",
  "canvas.legend": "About the lines",
  "canvas.legendHint":
    "Drawn from Kubernetes objects and variable values, not from traffic. Configured connection: an Ingress, or a secret or config file both services read. Guessed from variables: a variable's value names the other service's private address (Kubernetes Service).",
  "architecture.edges": (n: number) => plural(n, "connection", "connections"),
  "quickLook.label": (name: string) => `Quick look: ${name}`,
  "quickLook.open": "Open service page",
  "quickLook.upstream": "Upstream",
  "quickLook.downstream": "Downstream",
  "quickLook.noUpstream": "The map shows nothing connecting to this service.",
  "quickLook.noDownstream": "The map shows no service that this one connects to.",

  // Service page
  "service.tabs": "Service sections",
  "service.copyName": "Copy name for kubectl",
  "service.more": "More",
  "service.open": "Open website",
  "service.noDomain": "No public domain",
  "service.moreTabs": "Show more tabs",
  "service.delete": "Delete service",
  "service.notFound": "This service doesn't exist",
  "tab.overview": "Overview",
  "tab.logs": "Logs",
  "tab.deployments": "Deployments",
  "tab.networking": "Networking",
  "tab.variables": "Variables",
  "tab.settings": "Settings",
  "tab.terminal": "Terminal",
  "tab.storage": "Storage",
  "tab.events": "Events",
  "tab.usage": "Usage",
  "tab.connection": "Connection",
  "tab.files": "Files",
  "ops.restart": "Restart",
  "ops.later": "Arrives in a later version.",
  "overview.started": (ago: string) => `Started ${ago}`,
  "builds.word.pending": "Waiting to build",
  "builds.word.planning": "Planning",
  "builds.word.building": "Building",
  "builds.word.succeeded": "Built",
  "builds.word.failed": "Build failed",
  "builds.word.cancelled": "Build cancelled",
  "builds.word.none": "Not built yet",
  "builds.word.sourceFailed": "Can't get the source",
  "builds.word.notAllowed": "Builds aren't allowed yet",
  "builds.word.builderMissing": "Builder not found",
  "builds.word.retrying": "Retrying",
  "builds.rejected.deployKey":
    "The Git host refused the deploy key. Add it to the repository's deploy keys, without write access.",
  "builds.rejected.token":
    "The Git host refused the access token. Check that it can still read the repository.",
  "builds.showKey": "Show deploy key",
  "builds.defaultBranch": "Default branch",
  "builds.onBranch": (branch: string) => `Branch ${branch}`,
  "builds.suspended": "Builds are paused",
  "builds.image": "Newest image",
  "builds.autoOn": "new builds go live automatically",
  "builds.autoOff": "new builds are deployed by hand",
  "builds.settings": "Build settings",
  "builds.notReady": "The build isn't ready",
  "builds.builtWith": (tool: string) => `built with ${tool}`,
  "builds.builtByAi": "Dockerfile written by AI",
  "builds.agent.title": "Dockerfile and analysis",
  "builds.agent.from.agent": "AI wrote the Dockerfile in this build.",
  "builds.agent.from.previous":
    "This build reused the Dockerfile an earlier build saved, without using AI.",
  "builds.agent.from.repository":
    "The source has its own Dockerfile, so this build used it, without using AI.",
  "builds.agent.language": "Language",
  "builds.agent.port": "Port",
  "builds.agent.buildVariables": "Build variables",
  "builds.agent.runtimeVariables": "Runtime variables",
  "builds.agent.tokens": "Model tokens",
  "builds.agent.tokenCount": (input: string, output: string) => `${input} in, ${output} out`,
  "builds.deploy": "Deploy latest image",
  "builds.denied": (resources: string) =>
    `Build history is unavailable. Ask a project administrator for permission to list ${resources}.`,
  "builds.incomplete":
    "The build history didn't load in full. Open Deployments and refresh for the latest result.",
  "builds.choose": "Choose source",
  "builds.changeChoice": "Choose another source",
  "builds.chooseTitle": (name: string) => `Choose the source of ${name}`,
  "builds.several": (n: number) => `${n} sources build this image`,
  "builds.chooseHint": (n: number) =>
    `${n} sources build the image of this service. Build again will use the one you choose.`,
  "builds.useSource": "Use this source",
  "builds.useRebuild": "Build from this source",
  "builds.builtAgo": (ago: string) => `Built ${ago}`,
  "builds.alsoPushes": "Pushes to the same image repository",
  "confirm.chooseBuild": (container: string, build: string) =>
    `Use ${build} to build ${container}.`,
  "builds.rebuild": "Build again",
  "builds.rebuildNoCache": "Build again without the cache",
  "builds.moreActions": "More build actions",
  "builds.newDockerfile": "AI also writes a new Dockerfile, which uses tokens.",
  "builds.word.waitingUpload": "Waiting for upload",
  "builds.waitingUpload": (service: string) =>
    `Upload a folder or an archive to start building ${service}.`,
  "builds.sourceUpload": "Uploaded folder",
  "builds.upload": "Upload a folder",
  "builds.uploadBody": (build: string) =>
    `Builds the folder with the settings of ${build}. The service updates when the build finishes.`,
  "builds.managedDeploy": (tool: string) =>
    `${tool} manages this service's image and would overwrite image changes made here. Change the image in the configuration ${tool} uses.`,
  "builds.autoUpdate": "Auto-deploy new builds",
  "builds.autoUpdateHint": "Each new build goes live as soon as it finishes.",
  "builds.autoUpdatePolicy": (policy: string) =>
    `Keel updates this service using its ${policy} policy, set outside Zeabur OSS.`,
  "builds.keelUnavailable":
    "Auto-deploy needs the Keel component, which this cluster doesn't have and can't install on its Kubernetes version.",
  "builds.keelMissing": "Auto-deploy needs the Keel component, which this cluster doesn't have.",
  "imageUpdates.policy.other": (policy: string) => `Set outside Zeabur OSS: ${policy}`,
  "imageUpdates.policy.off": "Off",
  "imageUpdates.policy.patch": "Patch releases only",
  "imageUpdates.policy.minor": "Patch and minor releases",
  "imageUpdates.policy.major": "All new versions",
  "imageUpdates.policy.sameTag": "New image under the same tag",
  "imageUpdates.policyHint.off": "The service keeps its image until you change it.",
  "imageUpdates.reach.within": (tag: string, range: string, stop: string) =>
    `${tag} moves to newer ${range} versions. ${stop} and later wait for you.`,
  "imageUpdates.reach.major": (tag: string) =>
    `${tag} automatically moves to every newer version. A major version can need a data migration, as PostgreSQL does.`,
  "imageUpdates.reach.latest.patch":
    "latest moves to the newest version tag first, then takes only its patch releases.",
  "imageUpdates.reach.latest.minor":
    "latest moves to the newest version tag first, then takes its patch and minor releases.",
  "imageUpdates.reach.latest.major":
    "latest moves to the newest version tag first, then to every newer version.",
  "imageUpdates.reach.fullTag": (reach: string, tag: string) =>
    `${reach} After an update, the tag names the full version instead of ${tag}.`,
  "imageUpdates.policyHint.sameTag":
    "Updates when a scheduled check finds a new image under the same tag, such as latest.",
  "imageUpdates.tagOnly": (tag: string) =>
    `Version choices need a version tag, such as 8, 1.27 or 7.2.4. This image uses ${tag}.`,
  "imageUpdates.pinned":
    "The image is pinned to a digest, so it never changes. Use a tag to update it automatically.",
  "imageUpdates.other": (policy: string) =>
    `Keel updates this service with its ${policy} policy, set outside Zeabur OSS. Pick another option to replace it.`,
  "imageUpdates.when": "When",
  "imageUpdates.when.hourly": "Every hour",
  "imageUpdates.when.daily": "Every day",
  "imageUpdates.when.weekly": "Once a week",
  "imageUpdates.day": "Day",
  "imageUpdates.hour": "Time",
  "imageUpdates.hourlyHint": "Keel checks every hour.",
  "imageUpdates.utc": (when: string) => `Pick it in your time zone. Keel checks ${when}.`,
  "imageUpdates.window.weekly": (day: number, time: string) => `${weekdayEn(day)}s at ${time} UTC`,
  "imageUpdates.window.daily": (time: string) => `every day at ${time} UTC`,
  "imageUpdates.keelLabel": "Keel isn't installed",
  "imageUpdates.keelMissing":
    "Automatic updates need the Keel component, which this cluster doesn't have.",
  "imageUpdates.keelUnavailable":
    "Automatic updates need the Keel component, which this cluster doesn't have and can't install on its Kubernetes version.",
  "builds.trigger.webhook": "Pushed",
  "builds.trigger.poll": "New commit",
  "builds.trigger.manual": "Started manually",
  "builds.took": (seconds: number) =>
    seconds < 60 ? `took ${seconds} s` : `took ${Math.floor(seconds / 60)} min ${seconds % 60} s`,
  "builds.server": (node: string) => `on ${node}`,
  "builds.showPhases": "Show details",
  "builds.hidePhases": "Hide details",
  "builds.phase.fetch": "Get the source",
  "builds.phase.plan": "Analyze the project",
  "builds.phase.build": "Build the image",
  "builds.phase.push": "Push the image",
  "builds.phaseRunning.fetch": "Getting the source",
  "builds.phaseRunning.plan": "Analyzing the project",
  "builds.phaseRunning.build": "Building the image",
  "builds.phaseRunning.push": "Pushing the image",
  "builds.phaseFailed.fetch": "Couldn't get the source",
  "builds.phaseFailed.plan": "Couldn't analyze the project",
  "builds.phaseFailed.build": "Couldn't build the image",
  "builds.phaseFailed.push": "Couldn't push the image",
  "builds.phasesAllDone": "All done",
  "builds.phasesNotStarted": "Waiting to start",
  "builds.phasesDone": (done: number, total: number) => `${done} of ${total} phases done`,
  "builds.phasesTook": (time: string) => `${time} in all`,
  "builds.summary.archive": "Reads the uploaded folder",
  "builds.summary.branch": (branch: string, commit: string) => `${commit} from ${branch}`,
  "builds.summary.commit": (commit: string) => `Commit ${commit}`,
  "builds.summary.noPlan": "Uses the project's Dockerfile, so there's nothing to analyze",
  "builds.summary.skipped": "Didn't run",
  "builds.summary.keyRefused": "The provider refused the key",
  "builds.summary.modelUnknown": "The provider doesn't have this model",
  "builds.summary.stopped.ModelKeyMissing": "The key for the AI provider is missing",
  "builds.summary.stopped.ModelFailed": "The request to the AI provider failed",
  "builds.summary.stopped.NoAppFound": "Found no app to build",
  "builds.summary.stopped.SeveralApps": "Found several apps",
  "builds.summary.stopped.NeedsBuildVariable": "A build variable is missing",
  "builds.summary.stopped.NeedsPrivateDependency": "Can't read a private dependency",
  "builds.summary.stopped.UnsupportedPlatform": "Can't build for the platform it needs",
  "builds.summary.stopped.BudgetSpent": "AI ran out of time or tokens",
  "builds.summary.stopped.BuildKeepsFailing": "The Dockerfile AI wrote doesn't build",
  "builds.summary.language": (language: string) => `${language} project`,
  "builds.summary.planWaits": "Starts once the source is here",
  "builds.summary.buildWaits": "Starts once the analysis is done",
  "builds.summary.notReached": "Didn't start",
  "builds.summary.stepFailed": (step: string) => `“${step}” failed`,
  "builds.summary.stepRunning": (step: string) => `Running “${step}”`,
  "builds.summary.steps": (total: number, cached: number) =>
    `${total} ${total === 1 ? "step" : "steps"}, ${cached} reused from the last build`,
  "builds.summary.pushed": "Pushed to the image registry",
  "builds.summary.notPushed": "Not pushed",
  "builds.summary.pushWaits": "Pushes to the image registry once the image is built",
  "builds.stepName.from": "Base image",
  "builds.stepName.copy": "Copy files",
  "builds.stepName.workdir": "Set the working folder",
  "builds.stepName.metadata": "Look up the base image",
  "builds.stepName.dockerfile": "Read the Dockerfile",
  "builds.stepName.context": "Send the source to the builder",
  "builds.stepName.export": "Pack and push the image",
  "builds.cachedSteps": (count: number, steps: string) =>
    `${plural(count, "step reused its", "steps reused their")} last result: ${steps}`,
  "builds.noOutput": "This phase printed nothing.",
  "builds.state.succeeded": "Done",
  "builds.state.failed": "Failed",
  "builds.state.skipped": "Skipped",
  "builds.stepCached": "Cached",
  "builds.stepTook": (seconds: number) =>
    seconds < 10
      ? `${seconds.toFixed(1)} s`
      : seconds < 60
        ? `${Math.round(seconds)} s`
        : `${Math.floor(seconds / 60)} min ${Math.round(seconds % 60)} s`,
  "builds.stepRunning": "Running",
  "builds.stepStopped": "Stopped",
  "builds.earlierSteps": (count: number) =>
    count === 1 ? "1 earlier step isn't shown." : `${count} earlier steps aren't shown.`,
  "builds.earlierLines": (count: number) =>
    count === 1
      ? "(1 earlier line is in the raw log)"
      : `(${count} earlier lines are in the raw log)`,
  "builds.rawLog": "Raw log",
  "builds.hideRawLog": "Hide raw log",
  "builds.reason.PlanFailed":
    "Couldn't tell how to build this project. Upload the project's source, or add a Dockerfile to it.",
  "builds.reason.noFolder": "No folder arrived within 15 minutes. Upload it again to build.",
  "builds.reason.SourceFailed":
    "Couldn't get the source. Check the repository address, the branch, and the access permissions, then build again.",
  "builds.reason.RegistryCredentialsMissing":
    "The builder can't sign in to the image registry. Ask a cluster administrator to restore the registry credentials.",
  "builds.reason.Timeout":
    "The build ran out of time. Build again, and if it keeps running out of time, make the build smaller.",
  "builds.reason.BuildFailed":
    "The build stopped with an error. Open the details to see which step.",
  "builds.reason.NamespaceNotAllowed":
    "An administrator must allow builds in this project first, under Suggestions on the cluster page. Then build again.",
  "builds.reason.InfraError": "The build was interrupted partway. Build again.",
  "builds.reason.BuildkitdNotStarted":
    "The build engine didn't start, so building again won't help yet. The details below give the cause.",
  "builds.reason.QuotaExceeded":
    "This project has reached its limit for concurrent builds. This build starts when another one finishes.",
  "builds.reason.BuildkitdStarting": "The build engine is starting. This build begins shortly.",
  "builds.reason.OutOfMemory":
    "The build ran out of memory. Raise this project's build memory, or make the build smaller.",
  "builds.reason.stopped.ModelKeyMissing":
    "This project has no key for the AI provider. An administrator can add it.",
  "builds.reason.stopped.ModelFailed":
    "The request to the AI provider failed, so AI couldn't write a Dockerfile. Build again, and if it still fails, ask an administrator to check the model, the API address and the provider's usage limits.",
  "builds.reason.stopped.NoAppFound":
    "AI found no app to build here. Check the root directory in Build settings, or add a Dockerfile to the project.",
  "builds.reason.stopped.SeveralApps":
    "There are several apps here. Enter the folder of the one to build as the root directory in Build settings.",
  "builds.reason.stopped.NeedsBuildVariable":
    "The build needs a variable that isn't set. Add it to the build variables in Build settings, then build again.",
  "builds.reason.stopped.NeedsPrivateDependency":
    "The build needs a private package or repository it can't read. Open the details to see which one.",
  "builds.reason.stopped.UnsupportedPlatform":
    "This app can't be built for the platform it needs. Open the details to see which one.",
  "builds.reason.stopped.BudgetSpent":
    "AI ran out of time or tokens before the Dockerfile was ready. Build again. If that doesn't help, add a Dockerfile to the project, or ask an administrator to choose another model.",
  "builds.reason.stopped.BuildKeepsFailing":
    "AI wrote a Dockerfile, but the image still didn't build after several tries. Open the details to see the last error.",
  "builds.oom.open": "Open build settings",
  "builds.reason.Cancelled": "A newer build replaced this one, or someone cancelled it.",
  "builds.reason.other": "The build failed. Open the details to see why.",
  "builds.step": "Step",
  "builds.logsGone":
    "Logs are deleted with the build's replica, ten minutes after the build finishes.",
  "builds.noLogsYet": "This step hasn't started yet.",
  "builds.emptyLog": "No output.",
  "overview.status": "Status",
  "overview.lastStopped": (ago: string) => `Last stopped ${ago}`,
  "overview.waitingFor": (time: string) => `Waiting for ${time}`,
  "overview.domainsFailed": "Couldn't read the domains",
  "overview.restarted": (n: number) => (n === 1 ? "Restarted once" : `Restarted ${n} times`),
  "overview.why": "Why and what to do",
  "overview.causeUnknown": "No cause found yet.",
  "overview.stopsUnexplained": "The program stops after it starts. No cause found yet.",
  "overview.visitorsSee": "Visitors see an error page.",
  "overview.noneReady": "No replica is ready.",
  "overview.domainSays": (address: string, state: string) => `${address}: ${state}`,
  "overview.seeDiagnosis": "See the diagnosis",
  "failure.title": "Diagnosis",
  "failure.startedAfter": (change: string, minutes?: number) =>
    minutes === undefined
      ? `${change}, and errors began after that.`
      : minutes < 1
        ? `${change}, and errors began within a minute.`
        : `${change}, and errors began ${plural(minutes, "minute", "minutes")} later.`,
  "failure.nothingBefore": "No change on record in the hour before this started.",
  "failure.changes": "Changes before this started",
  "failure.checks": "What was checked",
  "failure.topic.logs": "Logs",
  "failure.topic.config": "Image, variables, and secrets",
  "failure.topic.memory": "Memory",
  "failure.topic.node": "Server",
  "failure.topic.history": "Earlier logs",
  "failure.historyOff": "Not kept: log history isn't turned on.",
  "failure.fixNoLogs":
    "Have the app write its error to the log before it stops. If a change above could explain this, undo it.",
  "overview.seeAll": "See all",
  "overview.updateImage": "Update image",
  "overview.connection": "Connection details",
  "overview.replicasReady": (ready: number, desired: number) =>
    ready === desired
      ? plural(ready, "replica ready", "replicas ready")
      : `${ready} of ${plural(desired, "replica", "replicas")} ready`,
  "overview.lastLines": "Latest logs",
  "overview.lastLinesFailed": "Couldn't read the logs.",
  "overview.lastLinesNone": "No output.",
  "usage.see": "See usage",
  "recent.title": "Recent history",
  "recent.deployed": "Deployed",
  "recent.current": "Current version",
  "recent.deploymentsFailed": "Couldn't read the deployment history.",
  "recent.noSamples": (range: string) => `No measurements in the last ${range}`,
  "recent.now": "Now",
  "recent.wentBack":
    "It went back to an earlier deployment. The cluster doesn't record when that happened.",
  "recent.restarted": "A replica restarted",
  "recent.keepsStopping": (n: number) =>
    `Stops after it starts, restarted ${n === 1 ? "once" : `${n} times`}`,
  "recent.recovered": "running again",
  "recent.canGoBack": "Previous version. You can roll back to it.",
  "recent.uploaded": "Folder uploaded",
  "recent.commit": (sha?: string) => `Deployed ${sha ?? "a build"}`,
  "recent.runsFailed": "Couldn't read the runs.",
  "recent.exitCode": (code: number) => `Exit code ${code}`,
  "numbers.title": "Key numbers",
  "numbers.site": "Website",
  "numbers.waiting": "Waiting work",
  "numbers.ready": "Ready replicas",
  "numbers.duration": "Duration",
  "numbers.diskSize": "Disk size",
  "numbers.count": (n: string) => n,
  "numbers.last": (range: string) => `Last ${range}`,
  "numbers.minutes": (n: number) => `${n} minutes`,
  "numbers.noneSucceeded": "No successful requests",
  "numbers.failures": (n: number, range: string) =>
    `${plural(n, "failure", "failures")} in the last ${range}`,
  "numbers.failed": (n: string) => `${n} failed`,
  "numbers.perMinute": (n: string) => `${n}/min`,
  "numbers.sinceStart": "Since this version started",
  "numbers.perReplica": (n: string) => `About ${n} per replica`,
  "numbers.upTo": (n: string) => `Up to ${n}`,
  "numbers.of": (whole: string) => `of ${whole}`,
  "numbers.ofServerDisk": (whole: string) => `of the server's ${whole}`,
  "numbers.measured": (ago?: string) => `Measured ${ago ?? "just now"}`,
  "numbers.answered": (status: number) => `answered ${status}`,
  "numbers.siteAnswered": (site: string, status: number) => `${site} answered ${status}`,
  "numbers.homeAnswered": (site: string, status: number) =>
    `the home page of ${site} answered ${status}`,
  "numbers.status": (status: number) => `HTTP ${status}`,
  "numbers.errorPage": (site: string, ago?: string) =>
    `Measured ${ago ?? "just now"}. ${site} shows an error page.`,
  "numbers.errorPageShort": "Visitors see an error page",
  "numbers.notReached": "Couldn't reach it from the cluster",
  "numbers.fromCluster": (url: string) =>
    `Couldn't reach ${url} from the cluster, so there is no response time. Some clusters can't reach their own public address.`,
  "numbers.unresolved": (host: string) =>
    `The cluster couldn't find an IP address for ${host}, so there is no response time. Check the domain's DNS record and the cluster's DNS.`,
  "numbers.unread": "Couldn't read",
  "numbers.storeFailed": "The metrics store didn't respond",
  "numbers.usageFailed": "metrics-server didn't respond",
  "numbers.notAtZero": "Not measured at 0 replicas",
  "numbers.usually": (time: string) => `Usually about ${time}`,
  "numbers.left": (time: string) => `In ${time}`,
  "numbers.asOf": (time: string) => `As of ${time}`,
  "details.title": "Service details",
  "details.kubernetesName": "Kubernetes name",
  "details.managedBy": "Managed by",
  "details.deployed": (when: string) => `Deployed ${when}`,
  "details.uploaded": "Folder uploaded from a computer",
  "details.contentUpdated": "content updated",
  "details.variablesChanged": "Changed variables",
  "details.variablesAdded": "Added variables",
  "details.variablesRemoved": "Removed variables",
  "details.otherChanges": "Other changes",
  "overview.image": "Image",
  "explain.replicas":
    "How many copies of the program run at the same time. With two or more, the others keep serving when one fails.",
  "explain.cpu":
    "How much processor time the program uses. 1 core means one processor core that is always busy.",
  "explain.memory":
    "How much memory the program uses. When it needs more than its maximum, it is stopped and started again.",
  "overview.createdBy": "Created by",
  "overview.documentation": "Documentation",
  "overview.replicaSettings": "Replica settings",
  "overview.someReady": (ready: number, desired: number) =>
    `${ready} of ${plural(desired, "replica", "replicas")} ready`,
  "overview.warnings": "Warnings",
  "uptime.missing": "Checking a domain needs one more component in the cluster.",
  "uptime.notRunning": "Prometheus Blackbox Exporter isn't running, so no domain is checked.",
  "uptime.refused": (why: string) => `VictoriaMetrics didn't accept this check: ${why}`,
  "uptime.state.waiting": "Waiting for the first check",
  "uptime.duration": "Response time",
  "uptime.week": "Last 7 days",
  "uptime.answered": (share: string) => `Answered ${share} of checks`,
  "uptime.alerts":
    "If the domain fails its check for 2 minutes in a row, the project's notification channels set to receive “Domain down” get a message.",
  "uptime.others": (list: string) =>
    `This check also covers ${list}. Edit its YAML to stop checking only this domain.`,
  "uptime.turnOn": "Start checking",
  "uptime.on": "Uptime checked",
  "uptime.failing": "Uptime check failing",
  "uptime.turnOff": "Stop checking",
  "domain.valid": "Valid configuration",
  "domain.pending": "Issuing certificate",
  "domain.elsewhere": "Points elsewhere",
  "domain.unknown": "Not confirmed",
  "domain.dns.elsewhere": (list: string) =>
    `DNS points to ${list}, not to the cluster. That's expected behind a CDN or proxy. Otherwise, change the record.`,
  "domain.dns.unknown": "The cluster got no DNS result. Try the DNS check again in a moment.",
  "domain.sslipName": (list: string) =>
    `This name resolves to ${list}, not to the cluster, because sslip.io reads the number right before the IP address as part of it. End that part of the name in a letter, or write the IP address with dashes, such as 203-0-113-7.sslip.io.`,
  "domain.addRecord": "Add this record at your DNS provider:",
  "domain.theRecord": "The record that points it here:",
  "domain.askAdmin":
    "The cluster's entry address is unknown. Ask a cluster administrator which address the domain should point to.",
  "domain.wildcard": (wildcard: string) =>
    `${wildcard} already covers this name, so it needs no record of its own.`,
  "domain.afterAdding": "After you add it, add a record at your DNS provider too.",
  "domain.noDns": "This domain needs no DNS setup.",
  "domain.step.name":
    "If the provider adds your main domain itself, enter only the part before it as the name.",
  "domain.record.now": (list: string) => `Now ${list}`,
  "domain.record.type": "Type",
  "domain.record.name": "Name",
  "domain.record.value": "Value",
  "domain.cert.ready": "Certificate issued",
  "domain.cert.until": (date: string) => `Certificate valid until ${date}`,
  "domain.cert.issuing": "cert-manager is issuing the certificate",
  "domain.cert.failed": "Certificate issuance failed",
  "domain.cert.retries": "cert-manager retries on its own.",
  "domain.cert.says": "cert-manager says",
  "domain.cert.rateLimited":
    "Let's Encrypt has a limit on new certificates for this domain and turned this one down for now.",
  "domain.cert.rateLimitedShared":
    "Let's Encrypt has a limit on new certificates for sslip.io, shared by everyone who uses it, and turned this one down for now. For a site people rely on, use your own domain.",
  "domain.noRecord": "No DNS record found",
  "domain.setUp": "Set up DNS",
  "domain.record": "DNS record",
  "domain.dnsOf": (host: string) => `DNS record for ${host}`,
  "domain.record.copy": (field: string) => `Copy ${field.toLowerCase()}`,
  "domain.step.add": (n: number): string =>
    n === 1 ? "Add this record at your DNS provider" : "Add these records at your DNS provider",
  "domain.step.change": (n: number): string =>
    n === 1
      ? "Change the record at your DNS provider to this one"
      : "Change the records at your DNS provider to these",
  "domain.step.proxied":
    "If a CDN or proxy is in front of this domain, another address is normal and you can leave the record as it is.",
  "domain.step.wildcard": (wildcard: string) =>
    `Ask an administrator to point ${wildcard} here. It covers this name.`,
  "domain.step.needs": (n: number): string =>
    n === 1 ? "This record points the domain here" : "These records point the domain here",
  "domain.step.found": (n: number): string =>
    n === 1 ? "This record points the domain here" : "These records point the domain here",
  "domain.result.missing": "No record found yet.",
  "domain.result.stillMissing":
    "Checked just now, and there is still no record. A new record can take a few minutes to appear.",
  "domain.result.notYet": "The record doesn't point to this cluster yet.",
  "domain.result.elsewhere": (list: string) => `The domain points to ${list} now.`,
  "domain.result.unclear": (list: string) =>
    `The domain points to ${list}. Open it in a browser. If your service appears, the setup is correct.`,
  "domain.result.found": "Record found. The domain points here.",
  "net.actionsFor": (host: string) => `Actions for ${host}`,
  "net.menu.edit": "Edit domain",
  "net.menu.remove": "Remove domain",
  "net.menu.removeWithRoute": (route: string) =>
    `Remove domain and route ${route}, which has no other domains`,
  "addr.openTitle": "Open to the internet",
  "reach.anyIn": "Public domains and services in all projects",
  "reach.anyOut": "All services and the internet",
  "domain.checkAgain": "Check again",
  "domain.checkUnread": "Couldn't read the connection check",
  "domain.checking": "Checking…",
  "pod.pods": "Replicas",
  "pod.named": (pod: string) => `Replica ${pod}`,
  "pod.none": "No replicas are running.",
  "pod.ready": "Ready",
  "pod.notReady": "Not ready",
  "pod.readyCount": (ready: number, total: number) => `${ready}/${total} ready`,
  "pod.restarts": (n: number) => plural(n, "restart", "restarts"),
  "pod.yaml": "YAML",
  "pod.primary": "Primary",
  "pod.logsOf": (pod: string) => `Logs of ${pod}`,
  "pod.terminalOf": (pod: string) => `Terminal of ${pod}`,
  "pod.filesOf": (pod: string) => `Files of ${pod}`,
  "replicas.count": (n: number) => plural(n, "replica", "replicas"),
  "replicas.ready": (ready: number, desired: number) =>
    `${ready} of ${desired === 1 ? "1 replica" : `${desired} replicas`} ready`,
  "replicas.oneServer": (server: string) => `All on ${server}`,
  "replicas.servers": (n: number) => `On ${n} servers`,
  "replicas.nearLimit": (memory: string) => `${memory}, near its limit`,
  "replicas.lastExit": (n: number, code: number, ago?: string) =>
    `Restarted ${plural(n, "time", "times")}, last${ago ? ` ${ago}` : ""} after exit code ${code}`,
  "replicas.lastOutOfMemory": (n: number, _code: number, ago?: string) =>
    `Restarted ${plural(n, "time", "times")}, last${ago ? ` ${ago}` : ""} because it went over its memory limit`,
  "replicas.previousLogs": "Logs from before the restart",
  "replicas.more": (pod: string) => `More for ${pod}`,
  "replicas.restart": "Restart replica",
  "replicas.copyName": "Copy full name",
  "replicas.yaml": "View YAML",
  "resources.title": "Resources",
  "resources.hint":
    "Reserved amounts and maximums from the replica template. Usage needs metrics-server.",
  "resources.container": "Container",
  "resources.cpu": "CPU",
  "resources.memory": "Memory",
  "resources.requests": "Reserved",
  "resources.limits": "Maximum",
  "connections.title": "Related services",
  "connections.to": "Connects to",
  "connections.from": "Used by",
  "connections.variables": "View variables",
  "connections.variablesOf": (service: string) => `View variables for ${service}`,

  // Logs
  "logs.noPods": "No replica is running",
  "logs.noPodsBody": "Logs come from a running replica. They appear here once one starts.",
  "logs.podOf": (pod: string) => `Replica ${pod}`,
  "logs.replaced": (old: string, current: string) => `${old} was replaced. Showing ${current}.`,
  "logs.gone": (pod: string) =>
    `${pod} no longer exists. Looking for the replica that took its place.`,
  "logs.container": "Container",
  "logs.run": "Run",
  "logs.run.current": "Current run",
  "logs.run.previous": "Before the last restart",
  "logs.run.last": (range: string) => `Last ${range}`,
  "logs.everyReplica": "All replicas",
  "logs.level": "Level",
  "logs.options": "Log options",
  "logs.openTerminal": "Open terminal",
  "logs.timestamps": "Show time",
  "logs.wrap": "Wrap lines",
  "logs.follow": "Live updates",
  "logs.following": "Updating live",
  "logs.filter": "Search logs",
  "logs.filterHint": "Start your search with - to hide matching lines.",
  "logs.error": "Error",
  "logs.warn": "Warning",
  "logs.info": "Info",
  "logs.download": "Download logs",
  "logs.lines": "Log lines",
  "logs.empty": "This replica hasn't written anything yet",
  "logs.noMatch": "No lines match",
  "logs.showAll": "Show all lines",
  "logs.jump": "Jump to latest",
  "logs.ended": "Stream ended",
  "logs.connecting": "Connecting…",
  "logs.resume": "Resume",
  "logs.refresh": "Refresh",
  "logs.count": (n: number) => plural(n, "line", "lines"),
  "logs.of": (n: number) => `of ${n}`,
  "logs.unavailable.no-previous-run": "No previous run: the container hasn't restarted.",
  "logs.unavailable.not-started": "No log yet: the container hasn't started.",
  "logs.unavailable.removed": "The cluster doesn't have the logs of this run.",
  "logs.unavailableFix.no-previous-run": "Read the current run's log instead.",
  "logs.unavailableFix.not-started":
    "Wait for the container to start. The replica's events say what it is waiting for.",
  "logs.unavailableFix.removed":
    "Wait a moment and refresh. To keep logs past restarts, send them to a log store.",
  "logs.currentRun": "Show current run",
  "logs.historyHint":
    "Lines every replica wrote, also replicas since replaced, from the log store.",
  "logs.historyLatest": (n: number) => `Latest ${n} lines`,
  "logs.historyNotInstalled": "Log history isn't turned on",
  "logs.historyNotInstalledBody":
    "Logs come from running replicas only. Install VictoriaLogs to keep new logs from then on.",
  "logs.whatHistory": "Reading this project's log history",
  "logs.historyRoles":
    "Project developers have it, as does anyone with Kubernetes' view role in the namespace. Viewers read no logs.",
  "logs.historyProxyHint":
    "Anyone with access to the log store can read every project’s logs. Usually only administrators have this permission.",
  "history.disabled":
    "An administrator turned off project history. You can still see current usage and logs kept by replicas.",
  "history.denied": "You don’t have permission to view uptime history in this project.",
  "history.unavailable": "Zeabur can’t read uptime history right now. Try again later.",
  "history.empty": "No checks reported results in this period. Try another time range.",
  "tools.off": "kubectl terminals are turned off",
  "tools.askAdmin": "A cluster administrator can turn them on.",
  "tools.offAdmin": "kubectl and server terminals are turned off",
  "tools.turnOn": "To turn them on, set ownAccess.terminals to true in the Helm values.",
  "tools.denied": "You don’t have permission to open a kubectl terminal here",
  "logs.queryRejected": "The log store rejected the query",
  "logs.historyUnavailable": "The log store didn't respond",
  "logs.source": "Show",
  "logs.source.app": "Application",
  "logs.duringRequest": (start: string, end: string) =>
    `From ${start} to ${end}. Log lines from that time are highlighted.`,
  "logs.backToRequests": "Back to requests",
  "requests.time": "Time",
  "requests.between": (from: string, to: string) => `${from} to ${to}`,
  "requests.search": "Search method or path",
  "requests.anyDuration": "Any response time",
  "requests.slowerThan": (duration: string) => `Over ${duration}`,
  "requests.status": "Status code",
  "requests.all": "All",
  "requests.method": "Method",
  "requests.url": "URL",
  "requests.earlier": "Load earlier requests",
  "requests.most": (n: number) =>
    `Up to ${plural(n, "request is", "requests are")} listed. Choose a shorter time range or add a filter to see earlier ones.`,
  "requests.latest": (n: number) => `Latest ${plural(n, "request", "requests")}`,
  "requests.count": (n: number) => plural(n, "request", "requests"),
  "requests.onlyDomains": "Only requests that came through a domain",
  "requests.started": "Started",
  "requests.ended": "Ended",
  "requests.connected": "Connected for",
  "requests.client": "Visitor address",
  "requests.received": "Request size",
  "requests.sent": "Response size",
  "requests.protocol": "Protocol",
  "requests.seeLogs": "View logs from that time",
  "requests.noMatch": "No requests match",
  "requests.none": (range: string) => `No requests in the last ${range}`,
  "requests.noneThen": "No requests in this time range",
  "requests.noDomain": "This service has no domain",
  "requests.noDomainWhat":
    "Only requests that come through a domain are listed here. Connections from other services in the cluster aren't.",
  "requests.outdated":
    "If someone did visit, update Traefik. New requests are listed from then on.",
  "requests.elsewhere": "Requests aren't recorded on this cluster",
  "requests.elsewhereWhat":
    "The list comes from the Traefik that Zeabur OSS installs. This cluster's domains are served by something else.",
  "requests.needsStore": "The request list needs VictoriaLogs",
  "requests.needsStoreWhat":
    "Requests are kept from the moment it is installed. Earlier ones aren't added.",
  "requests.installStore": "Install VictoriaLogs",
  "requests.whatRead": "Reading this project's requests",
  "dock.show": "Show terminal",
  "dock.hide": "Hide terminal",
  "dock.resize": "Terminal height",
  "dock.close": (name: string) => `Close ${name}`,
  "dock.count": (count: number) => (count === 1 ? "1 terminal" : `${count} terminals`),
  "dock.emptyTitle": "No project is open",
  "dock.emptyBody":
    "Open a project to choose a service and a replica. You can also open a terminal from search.",
  "dock.places": "Where to open a terminal",
  "dock.new": "New terminal",
  "dock.closeNew": "Close new terminal",
  "dock.connect": "Connect",
  "dock.inProject": (project: string) => `Project ${project}`,
  "dock.notRunning": "Not running",
  "dock.gone": "This service is no longer in the project",
  "terminal.label": "Terminal",
  "terminal.noPodsBody":
    "A terminal opens inside a running replica. One can open once a replica starts.",
  "terminal.pod": "Replica",
  "terminal.connecting": "Connecting…",
  "terminal.open": "Connected",
  "terminal.reconnect": "Reconnect",
  "terminal.exited": (code: number) => `Exited with code ${code}`,
  "terminal.ended": "Ended",
  "terminal.notOpened": "The terminal didn't open",
  "terminal.noShell": "This container has no shell",
  "terminal.noShellBody":
    "Slim images often leave it out. A debug container adds one to this replica, beside the app.",
  "terminal.debugStarting": "Starting the debug container…",
  "terminal.debugEnded": "The debug container has ended. Open another to continue.",
  "terminal.debugOpen": "Connected to the debug container",
  "terminal.failed": "The container runtime ended the session.",
  "terminal.idle": "Closed after 15 minutes without input or output.",
  "terminal.lost": "Connection lost.",
  "terminal.rbac":
    "Opening a terminal needs permission to run commands in this project's containers. Send this to an admin. It grants only that permission, and only in this project:",
  "terminal.roleLabel": "Role and RoleBinding",
  "tools.about":
    "This terminal includes kubectl and helm and acts as you in this project. It runs in a temporary container that gets deleted when you're done.",
  "tools.terminal": "kubectl terminal",
  "tools.localTitle": "Not available when Zeabur OSS runs on your computer",
  "tools.yours": "Your kubectl terminals",
  "tools.starting": "Starting…",
  "tools.ready": "Ready",
  "tools.stopping": "Stopping",
  "tools.stopsAt": (when: string) => `Stops ${when}`,
  "tools.open": "Open",
  "tools.stop": "Stop",
  "tools.reopen": "Reopen",
  "clusterTools.about":
    "This terminal includes kubectl and helm and acts as you across the cluster. kubectl starts in the default namespace. The terminal runs in a temporary container that gets deleted when you're done.",
  "clusterTools.tab": "cluster",
  "buildPermissions.lead":
    "Zeabur Builder will be able to build in these projects. This won't change its cluster-wide permissions.",
  "buildPermissions.done": "No projects need build permissions.",
  "storeFence.title": "Let only the store's own components and Zeabur OSS connect",
  "storeFence.what": "Planning connection rules for the store (NetworkPolicy)",
  "storeFence.lead":
    "After you apply the change, project replicas can't reach the store. Only the store's own components and Zeabur OSS can still connect. When you use zeaburctl ui or Zeabur Desktop on your computer, they read the store through the Kubernetes API server (kube-apiserver). You can see history only when the store and kube-apiserver run on the same server.",
  "clusterTools.title": "Open a kubectl terminal for the cluster",
  "clusterTools.what": "Opening a kubectl terminal for the cluster",
  "clusterTools.starts": (namespace: string) =>
    `Starts a temporary container with kubectl and helm for you, in ${namespace}. kubectl starts in the default namespace and reaches every namespace you can.`,
  "nodeShell.action": "Server terminal",
  "nodeShell.terminal": "Terminal",
  "nodeShell.actionOn": (node: string) => `Server terminal on ${node}`,
  "nodeShell.tab": "Server",
  "nodeShell.open": "Open terminal",
  "nodeShell.notice": (server: string) =>
    `You are root on ${server}. A cluster event records who opened this terminal.`,
  "nodeShell.about": (server: string) => `A shell on ${server}, as root`,
  "ownTerminal.title": (place: string) => `Open a terminal for ${place}`,
  "ownTerminal.copy": "Copy the command",
  "ownTerminal.leftPod": (server: string) =>
    `The command opens a shell as root on ${server} and creates a Pod in kube-system. The Pod stays after you close the shell, so delete it when you are done. kubectl prints its name.`,
  "ownTerminal.opening": (place: string) => `Opening a terminal for ${place}…`,
  "ownTerminal.opened": (place: string) => `Opened a terminal for ${place}`,
  "ownTerminal.why.browser": "Run this command in a terminal on this computer.",
  "ownTerminal.why.noKubectl":
    "kubectl isn't installed on this computer. Install it and try again, or run this command where kubectl is installed.",
  "ownTerminal.why.noTerminal":
    "Couldn't find a terminal app on this computer. Run this command in the one you use.",
  "ownTerminal.missingApp": (app: string) =>
    `Couldn't find ${app}, so the terminal opened in the system default. Choose another app in the settings of Zeabur Desktop.`,
  "ownTerminal.debug":
    "This container has no shell, so a debug container was added. It stays until the replica is replaced.",
  "ownTerminal.openedServer": (server: string) => `Opened a terminal for ${server} as root`,
  "ownTerminal.limit": (hours: number) => `It lasts up to ${hours} hours.`,
  "ownTerminal.why.notStarted":
    "The terminal app didn't start. Run this command in the terminal you use.",
  // Variables
  "vars.envGroup": "Environment variables",
  "vars.none": "No environment variables yet",
  "vars.noneHint": "Add them one by one, or switch to .env to paste several at once.",
  "vars.filter": "Filter variables",
  "vars.noMatch": "No variables match",
  "vars.fromCluster": "Provided by the system",
  "vars.reveal": (secret: string) => `Show values in ${secret}`,
  "vars.hide": (secret: string) => `Hide values in ${secret}`,
  "vars.revealAll": "Show secret values",
  "vars.lockedHint": "You don't have permission to read secrets, so their values stay hidden.",
  "vars.hideAll": "Hide secret values",
  "vars.view": "View",
  "vars.list": "List",
  "vars.allKeys": "All keys",
  "vars.keysUnknown": "Couldn't read the number of keys",
  "vars.keys": (n: number) => plural(n, "key", "keys"),

  // Networking
  "net.publicTitle": "Domains",
  "net.filter": "Filter domains",
  "net.noMatch": "No domains match.",
  "net.noHttps": "No HTTPS",
  "net.publicEmpty": "No public domains yet",
  "net.publicNeedsPrivate":
    "A domain sends requests to the service's private address, so it needs one first.",
  "net.privateEmpty": (name: string) => `${name} has no private address`,
  "net.port": (port: string) => `Port ${port}`,
  "net.anyPort": "The only port",
  "net.addPrivate": "Add a private address",
  "net.privatePort": "Port",
  "net.privatePortHint": "The port your app listens on.",
  "net.imageDeclares": (n: number, ports: string) =>
    `The image declares ${n === 1 ? "port" : "ports"} ${ports}.`,
  "net.addImagePort": (port: number) => `Add a private address on port ${port}`,
  "net.privateWillBe": (address: string) => `Other services will reach it at ${address}.`,
  "net.privateAlso": (ports: string) =>
    `It also gets the other ports its containers declare: ${ports}.`,
  "net.alsoDomain": "Also give it a public domain",
  "net.privateExpressions":
    "It picks its replicas with matchExpressions, which a Kubernetes Service can't. To add a private address, apply a Service whose selector matches its replicas' labels.",
  "net.noneTitle": (name: string) => `${name} can't receive connections`,
  "net.noneBody":
    "It has no private address and no public domain. A background service that only makes outgoing connections needs neither, and can still reach other services and the internet.",
  "net.scheduledTitle": (name: string) => `${name} doesn't receive traffic`,
  "net.scheduledBody":
    "A job runs and exits, so nothing connects to it. It can still connect to other services and the internet.",
  "reach.fromDomains": "Public domains",
  "net.anyHost": "Any host",
  "net.defaultBackend": "Default backend",

  // Storage
  "storage.title": "Disks",
  "volume.fullestOf": (used: string, n: number) =>
    `${used}, the fullest of ${plural(n, "measured replica", "measured replicas")}`,
  "volume.full": (grows: boolean): string =>
    grows
      ? "When it is full, the app's writes fail. Free space on it, or give it a larger size."
      : "When it is full, the app's writes fail. It can't grow, so free space on it.",
  "volume.state.not-installed": "Disk usage isn't shown: there is no metrics store.",
  "volume.state.refused": "Disk usage isn't shown: reading the metrics store was refused.",
  "volume.state.failed": "Disk usage isn't shown: the metrics store didn't respond.",
  "volume.state.not-collected":
    "Disk usage isn't shown: the metrics store has no kubelet disk metrics for this service.",
  "storage.emptyJob": "To add a disk to a Job, edit its YAML.",
  "storage.pending": "Waiting for storage",
  "storage.lost": "Storage lost",
  "storage.mountPath": "Mount path",
  "storage.fromConfig": (name: string) => `Config file ${name}`,
  "storage.fromSecret": (name: string) => `Secret ${name}`,
  "storage.scratch": "Scratch space, emptied when the replica is replaced",
  "storage.fromCluster": "Provided by Kubernetes",
  "storage.otherMounts": "Other mounts",
  "common.edit": "Edit",
  "storage.readOnly": "Read-only",
  "storage.writable": "Read and write",
  "storage.blocked": (n: number) => `Fix ${plural(n, "disk", "disks")} to save.`,
  "storage.problem.badPath": "Enter an absolute path, such as /data.",
  "storage.problem.pathTaken": "Another mount uses this path.",
  "storage.problem.badSize": "Enter a size such as 1 GiB.",
  "storage.problem.shrinks": "A disk can grow but never shrink.",
  "storage.problem.badName": "Use lowercase letters, digits and -.",
  "storage.problem.nameTaken": "This name is already in use. Choose another one.",
  "storage.problem.badClaimName": "Use lowercase letters, digits, - and ., at most 253 characters.",
  "storage.problem.noClass": "Choose one, or the disk stays pending.",
  "storage.class": "Storage class",
  "storage.kind.local": "Local disk",
  "storage.kind.replicated": "Replicated disk",
  "storage.kind.other": (provisioner: string) => `Disk by ${provisioner}`,
  "storage.option": (kind: string, name: string, isDefault: boolean) =>
    `${kind} (${name}${isDefault ? ", default" : ""})`,
  "storage.about.local": "Fastest, but kept on one server: replicas that use it run only there.",
  "storage.about.replicated": "Copied to several servers, so it moves with its replicas.",
  "storage.about.other": "How it behaves is up to its driver.",
  "storage.container": "Mount in container",
  "storage.grows": "It can grow later, not shrink.",
  "storage.fixedSize": "It can't grow once created, so choose the size it needs.",
  "storage.growUnknown": "Whether it can grow later is up to the cluster's storage class.",
  "storage.selfReplicating": (engine: string) =>
    `${engine} copies its data to its other replicas itself, so local disks suit it.`,
  "storage.choosing": "Choosing a storage class",
  "storage.choose": "Choose a storage class",
  "storage.noDefault": "The cluster has no default storage class.",
  "storage.onDefault": "New disks go on the cluster's default storage class.",
  "storage.fixed": (name: string, elsewhere: boolean) =>
    elsewhere
      ? `${name} can't expand disks. If you need more space, create a disk using a storage class that supports expansion, copy the data to it, then delete the old disk.`
      : `${name} can't expand disks, and no storage class in this cluster supports expansion. If you need more space, ask a cluster administrator to add one that does, such as Longhorn.`,
  "common.view": "View",
  "project.entry.data": "Data",
  "data.disks": "Disks",
  "data.name": "Name",
  "data.actions": "Actions",
  "data.full": (disks: string) => `Full: ${disks}`,
  "data.almostFull": (disks: string) => `Almost full: ${disks}`,
  "data.fullHint": "New data can't be written. What is already there is kept.",
  "data.almostFullHint": "When no space is left, new data can't be written.",
  "data.cannotExpand": (hint: string) => `${hint} It can't be expanded here.`,
  "data.expand": "Expand disk",
  "data.serverLeft": (free: string) => `${free} left on the server's disk`,
  "data.serverShared": (server: string) => `All disks share the space of ${server}`,
  "data.serverUse": (used: string, whole: string) =>
    `${used} of ${whole} used. All disks share this space.`,
  "data.viewServer": "View server",
  "data.replicaPath": (path: string, n: number) => `${path}, one for each of ${n} replicas`,
  "data.delete": "Delete",
  "data.filter": "Filter disks",
  "data.noMatch": "No disks match",
  "data.unread": "The disk list is incomplete for the reasons above. Refresh to try again.",
  "data.none": "This project has no disks",
  "data.noneHint": "When a service has to keep files, add a disk in its Settings.",
  "data.change": (service: string) => `Change a disk of ${service}`,
  "data.openDatabase": "Open database",
  "data.databaseSize": "A database's disk can't be resized here.",
  "disk.fact.names": "Names in the cluster",
  "disk.title": "Disk",
  "disk.more": "More disks",
  "disk.moreHint": "A service can use several disks.",
  "disk.add": "Add disk",
  "disk.size": "Size",
  "disk.sizeHint": "It can grow, not shrink.",
  "disk.newSizeHint": (grows?: boolean): string =>
    grows === undefined
      ? "Whether it can grow later is up to the cluster."
      : grows
        ? "It can grow later, not shrink."
        : "It can't change later, so choose the size you need.",
  "disk.pathHint": "Files your app writes in this folder are kept on the disk.",
  "disk.moveHint": "The folder where the app stores files.",
  "disk.about": (parts: string[]) => `${parts.join(". ")}.`,
  "disk.changed": (changes: string) => `Changed: ${changes}`,
  "disk.volumeName": "Name in the YAML",
  "disk.volumeNameHint": "The service's configuration refers to the disk by this name.",
  "disk.fixed": (elsewhere: boolean): string =>
    elsewhere
      ? "This disk can't grow. For more room, add a disk that can, copy the files to it, then delete this one."
      : "This disk can't grow, and neither can any other in this cluster. For more room, ask a cluster administrator to add storage that can.",
  "disk.room.shared": (server?: string) =>
    `No limit, shares the space of ${server ?? "its server"}`,
  "disk.room.used": (used: string, whole: string) => `${used} of ${whole} used`,
  "disk.room.full": (whole: string) => `All ${whole} used`,
  "disk.room.unknown": "Size unknown",
  "disk.serverUse": (server: string | undefined, used: string, whole: string) =>
    `${used} of ${whole} used on ${server ?? "its server"}`,
  "disk.serverFull": (server: string | undefined, share: string) =>
    `The disk of ${server ?? "its server"} is ${share} full. When no space is left, the app's writes fail.`,
  "disk.place.copiesOn": (servers: string) => `A copy on each of ${servers}`,
  "disk.place.copies": (n?: number) => `Set to keep ${n ?? "several"} copies`,
  "disk.place.servers": (servers: string, n: number) =>
    n === 1 ? `Only on ${servers}` : `Each replica's on its own server (${servers})`,
  "disk.place.oneServer": "Only on one server",
  "disk.place.firstUse": "On the server its first replica starts on",
  "disk.place.anywhere": "Not tied to one server",
  "disk.place.degraded": (ready: number, wanted: number) =>
    `${ready} of ${wanted} copies can be used`,
  "disk.survives": "The data can still be used when one server fails.",
  "disk.fails": (server?: string) =>
    `When ${server ?? "that server"} fails, the data can't be used.`,
  "disk.cluster.use": (used: string, all: string) => `${used} of ${all} used`,
  "disk.cluster.project": "Project",
  "disk.cluster.component": "Cluster component",
  "disk.cluster.all": "All disks",
  "disk.cluster.none": "No disks yet",
  "disk.cluster.left": (size: string) => `${size} left`,
  "disk.cluster.view": (server: string) => `View disks on ${server}`,
  "disk.cluster.search": "Search disks",
  "disk.withoutPod": "No Pod using it",
  "disk.withoutPodSince": (date: string) => `No Pod since ${date}`,
  "disk.cluster.withoutPod": (n: number) => `No Pod using it ${n}`,
  "disk.cluster.partial": "There are too many disks to list, so this isn't all of them.",
  "disk.cluster.refused": "You don't have permission to list every disk in the cluster.",
  "disk.cluster.byProject": "Disks by project",
  "disk.gone": "This disk no longer exists.",
  "disk.cluster.filter": "Show",
  "disk.cluster.server": "Server",
  "disk.fact.room": "Space",
  "disk.fact.usedBy": "Used by",
  "disk.fact.place": "Location",
  "disk.fact.replicas": "Replicas",
  "disk.eachReplica": (n: number, measured: boolean) =>
    `Each of the ${n} replicas has its own.${measured ? " The fullest one is shown above." : ""}`,
  "disk.usedBy": (service: string, path: string) => `${path} in ${service}`,
  "disk.latestBackup": (at: string) => `Latest: ${at}`,
  "disk.option.copies": (n?: number) =>
    n === undefined ? "A copy on several servers" : `A copy on each of ${n} servers`,
  "disk.option.copiesHint": (n?: number) =>
    `Still works when one server fails. Writes are slower, and it takes ${n === undefined ? "several times" : n === 2 ? "twice" : `${n} times`} the space.`,
  "disk.option.copiesAgain": (n?: number) =>
    `Keeps ${n ?? "several"} copies of each replica's data. Writes are slower, and it takes ${n === undefined ? "several times" : n === 2 ? "twice" : `${n} times`} the space.`,
  "disk.option.one": "On one server only",
  "disk.option.oneHint":
    "Reads and writes fastest, and takes up space for one copy. Can't be used while that server is down.",
  "disk.option.each": "Each replica's data on its own server only",
  "disk.option.eachHint": (engine: string) =>
    `Reads and writes fastest. ${engine} already keeps a copy in each replica.`,
  "disk.option.other": (by: string) => `Storage from ${by}`,
  "disk.option.otherHint": "How it keeps the data is up to this storage.",
  "disk.new.happens": "What happens when you add it",
  "disk.new.empty": (path?: string) =>
    `The new disk is empty: files already in ${path ?? "this folder"} aren't moved to it`,
  "disk.new.shared":
    "It has no size limit of its own, and shares the server's space with other data",
  "disk.new.sameServer": (n: number) =>
    `The ${n} replicas share this disk, so they all have to run on one server`,
  "disk.delete": "Delete disk",
  "storage.defaultAfterDelete": (kept: boolean): string =>
    kept
      ? "This storage class keeps files by default."
      : "This storage class deletes files by default.",
  "disk.delete.noPolicy":
    "Couldn't read this disk's reclaim policy, so its files may be deleted too. Copy out any files you want to keep.",
  "disk.delete.hint": "The next step shows whether the files are kept.",
  "disk.delete.title": (disk: string) => `Delete ${disk}`,
  "disk.delete.withoutPod":
    "A stopped service or a scheduled job has no Pod, but may still need this disk.",
  "disk.delete.unused": (service: string, path: string) =>
    `${service} can no longer read the files in ${path}.`,
  "disk.delete.lastBackup": (at: string) => `Its last backup is from ${at}.`,
  "disk.delete.lastRun": (at: string) =>
    `Its last backup ended ${at}. No disk restore point is listed. Back up the disk before deleting it.`,
  "disk.delete.noBackup": "This disk has no backup.",
  "disk.delete.backupUnknown":
    "Disk backup records unavailable. Save a copy of the files before deleting this disk.",
  "disk.delete.understood": (disk: string, kept: boolean) =>
    kept
      ? `I understand the service can no longer read the files on ${disk}`
      : `I understand the files on ${disk} will be deleted`,
  "disk.delete.backUpFirst": "Back up first",
  "storage.dataAfterDelete": (kept: boolean): string =>
    kept ? "Data stays after the disk is deleted." : "Deleting the disk deletes its data.",

  // Palette
  "palette.search": "Jump to a project, service, replica, or domain",
  "palette.recent": "Recent",
  "palette.actions": "Actions",
  "palette.openLogs": (name: string) => `Open logs of ${name}`,
  "palette.openTerminal": (name: string) => `Open a terminal in ${name}`,
  "palette.openVariables": (name: string) => `Open the variables of ${name}`,
  "palette.openChanges": (name: string) => `View deployments for ${name}`,
  "palette.toggleTheme": "Switch theme",
  "palette.components": "Components",
  "palette.empty": "Nothing found.",
  "palette.in": (what: string, namespace: string) => `${what} in ${namespace}`,
  "palette.move": "move",
  "palette.open": "open",

  // Settings
  "settings.title": "Settings",
  "settings.preferences": "Preferences",
  "settings.languageHint": "Messages from the cluster stay in English.",
  "settings.theme": "Theme",
  "settings.timeZone": "Time zone",
  "settings.timeZoneDevice": "This device",
  "settings.timeZoneHint": (zone: string) =>
    `This device is in ${zone}. kubectl and most logs use UTC.`,
  "settings.terminal": "Connect from a terminal",
  "settings.terminalLead":
    "A kubeconfig that signs in with Zeabur Identity lets you run kubectl, zeaburctl ui, and zeaburctl up as yourself. To have a coding agent such as Claude Code or Codex write it, copy this prompt into the agent:",
  "settings.terminalPrompt": (origin: string, page: string, apiServer?: string) =>
    `Write a kubeconfig that signs me in to my Zeabur OSS cluster with my own account by following the section "Sign in with kubectl" of ${page}.\nZeabur OSS is at ${origin}.${apiServer ? `\nThe Kubernetes API is at ${apiServer}.` : ""}\nFind the CA certificate, the API address, and the issuer as the page says. If you read them with an admin kubeconfig or on the server, copy only these values into the new kubeconfig, never the admin credentials.\nThen run kubectl auth whoami with the new kubeconfig. If it asks me to sign in in my browser, wait until I do, then show me the command output.`,
  "settings.terminalApiServer": "The Kubernetes API address your administrator set:",
  "settings.terminalSteps": "Set up terminal access manually",
  "shell.catalog": "Zeabur Catalog",
  "settings.components": "Components",
  "settings.installed": "Installed",
  "settings.installCommand": "Install",
  "settings.removeCommand": "Remove",
  "installer.installTitle": (names: string) => `Install ${names}`,
  "installer.removeTitle": (name: string) => `Remove ${name}`,
  "components.word.installFailed": "Install failed",
  "components.word.removeFailed": "Removal failed",
  "components.word.down": "Stopped working",
  "components.notReady": (name: string) => `${name} has no ready replica`,
  "components.word.incomplete": "Install not finished",
  "components.word.changed": "Changes to apply",
  "components.word.installing": "Installing",
  "components.word.removing": "Removing",
  "components.word.update": "Update available",
  "components.word.running": "Running",
  "components.word.installed": "Installed",
  "components.search": "Search components",
  "components.none": "No components match.",
  "components.can": "Can be installed",
  "components.canWhy":
    "Install one when you need it. Creating a database or deploying from Git also asks for the components it needs.",
  "components.healthUnread": "Couldn't read the health status of installed components.",
  "components.column.state": "Status",
  "components.column.component": "Component",
  "components.column.memory": "Memory",
  "components.logs": "View logs",
  "components.why": "View reason",
  "components.continue": "Continue",
  "components.update": "Update",
  "components.notHere": "Not supported on this cluster",
  "components.detail.version": "Version",
  "components.detail.from": "Installed by",
  "components.detail.permissions": "Permissions",
  "components.permissionsDetail": "View permissions",
  "components.detail.license": "License",
  "components.detail.evidence": "Detected by",
  "components.detail.homepage": "Project home page",
  "components.detail.runsOn": "Supported distributions",
  "components.idleTotal": (memory: string) => `About ${memory} of memory when idle`,
  "components.about": (memory: string) => `about ${memory}`,
  "components.gitops": "Install with Flux or Argo CD",
  "components.gitopsAnchor": "print-the-manifests-and-apply-them",
  "components.majorUpdate": "Major version update",
  "components.updateTo": (version: string) => `Update to ${version}`,
  "components.applyChanges": "Apply changes",
  "components.installingCount": (n: number) => `Installing ${n} component${n === 1 ? "" : "s"}`,
  "components.workingCount": (n: number) => `Working on ${n} component${n === 1 ? "" : "s"}`,
  "components.allDone": "All done",
  "components.someStopped": "Some changes need attention",
  "components.untested": (name: string) =>
    `Zeabur Catalog hasn't tested ${name} on a cluster like this one.`,
  "components.someNodes": (name: string, others: string, selected: boolean) =>
    selected
      ? `${name} doesn't run on this cluster's ${others} servers. Its replicas run on the other servers only.`
      : `${name} doesn't run on this cluster's ${others} servers, and its chart doesn't pick servers by architecture. Its replicas can land on those servers and fail to start.`,
  "components.restarts": (name: string) =>
    `${name} moves these databases to a new image. Each database restarts one replica at a time.`,
  "components.restartStops": "one replica, so it is unavailable for a short time",
  "components.unchanged": (name: string) =>
    `Zeabur OSS didn't install or configure ${name}, so it won't change any of its settings. To use the two together, add these lines to the Helm values for ${name}.`,
  "components.conflicts": (n: number) =>
    `${plural(n, "setting", "settings")} changed with another tool`,
  "components.conflictOwner": (manager: string, object: string) =>
    `Changed by ${manager}, in ${object}`,
  "components.conflictOptional":
    "Updating applies the Zeabur OSS settings. The component keeps working without the update.",
  "components.keepChanges": "Review with my changes",
  "components.notSaved": "Nothing was saved. Your changes are still here.",
  "components.notSet": "Default",
  "components.yourValue": "Your value",
  "components.conflictNow": "Now",
  "components.conflictZeabur": "After",
  "components.conflictController": (managers: string) =>
    `${managers} will change these values back`,
  "components.takeOver": "Use Zeabur OSS settings",
  "components.steps": "Steps",
  "components.rewrite": (kept: string, name: string) =>
    `${kept} keeps running. Only the settings ${name} added are removed.`,
  "components.op.apply": "Update",
  "components.op.delete": "Delete",
  "components.checks": "Health checks",
  "components.leftovers": "Stays on the cluster",
  "components.leftoversWhy":
    "Removing doesn't delete these. Delete them yourself when nothing needs them.",
  "components.state.pending": "Not started",
  "components.state.waiting": "In progress",
  "components.state.ready": "Ready",
  "components.state.failed": "Failed",
  "components.waitsFor": (name: string) => `Waiting for ${name} to be ready`,
  "components.chart.failure.imagePull": "The installer couldn't pull its image.",
  "components.chart.failure.fieldConflict":
    "Another tool manages a field the installer needs to change.",
  "components.chart.failure.timeout": "The installation timed out.",
  "components.chart.failure.chartNotFound": "The requested package or version wasn't found.",
  "components.chart.failure.gone": "The installer replica is gone, so the cause is unknown.",
  "components.chart.failure.other": "The installer didn't report a cause.",
  "components.chart.deployed": "Deployed",
  "components.chart.job": "Install job",
  "components.chart.release": "Helm release",
  "components.chart.revision": (revision: number) => `revision ${revision}`,
  "components.chart.changedAt": (when: string) => `updated ${when}`,
  "components.chart.workloads": "Workloads",
  "components.chart.ready": (ready: number, total: number) => `${ready}/${total} ready`,
  "components.chart.outside":
    "Someone deployed this component outside Zeabur OSS after the installation failed.",
  "components.catalog": (version: string, when: string) =>
    when ? `Zeabur Catalog ${version}, read ${when}` : `Zeabur Catalog ${version}`,
  "components.catalogKept": (error: string) => `Couldn't read a newer version: ${error}`,
  "components.catalogUnreachable": "Couldn't download the component catalog",
  "components.catalogUnaffected":
    "Installed components and services aren't affected. You can install or update components once the connection is back.",
  "components.catalogInMemory": (error: string) =>
    `kept in memory only, so a restart downloads it again: ${error}`,
  "components.memoryIdle": (idle: string) => `Uses about ${idle} of memory when idle.`,
  "components.memoryBuild": (total: string, idle: string) =>
    `Uses about ${total} of memory with one build running, ${idle} when idle.`,
  "components.memoryLoad": (total: string, idle: string) =>
    `Uses about ${total} of memory under load, ${idle} when idle.`,
  "components.memoryWork": (total: string, idle: string) =>
    `Uses about ${total} of memory while it works, ${idle} when idle.`,
  "components.packagedAnchor": "change-settings-of-built-in-components",
  "components.registryAddress": "Registry address",
  "components.yaml": "Other settings (YAML)",
  "components.useDefault": "Use the default",
  "components.generatedSecret": "If you leave it blank, a random value is generated.",
  "components.keptSecret": "Set at the last install. Paste a new value to replace it.",
  "components.moveLocation": "Move the storage location",
  "components.keepAgent": "Keep the AI builder",
  "components.onePerLine": "One per line.",
  "components.badItem": (item: string) => `“${item}” isn't in the right format.`,
  "components.noNamespaces": "No namespaces to choose from.",
  "components.releaseHint":
    "Override other values of the Helm chart in YAML. They are kept in the cluster's HelmChartConfig, where kubectl can change them too.",
  "components.inputsHint": (names: string) =>
    `Enter values for ${names} in YAML, for example storageClass: fast. These values update the release's objects and are saved in an annotation on those objects.`,
  "components.unsupported.contributesWithoutChart":
    "This component changes other components' settings and has no Helm chart of its own, so it can't be installed.",
  "components.unsupported.newerRelease":
    "This version of Zeabur OSS can't install this component. Update Zeabur OSS first.",
  "components.unsupported.unreadable":
    "This version of Zeabur OSS can't read this component in Zeabur Catalog. Update Zeabur OSS first.",
  "components.howToInstall": "How to install",
  "components.for.d": (n: number) => plural(n, "day", "days"),
  "components.for.w": (n: number) => plural(n, "week", "weeks"),
  "components.for.y": (n: number) => plural(n, "year", "years"),
  "components.view": "View",
  "crowdsec.title": "Block attacks",
  "crowdsec.visits": (n: string) => `${n} visits checked since CrowdSec last started`,
  "crowdsec.blocked": (n: number) => `Blocked ${n}`,
  "crowdsec.noAttacks": "No attack has been seen.",
  "crowdsec.open": "View component",
  "crowdsec.recording.why":
    "To start blocking attackers, turn on “Block attackers” in the component's settings.",
  "crowdsec.noVisits": "No visits to check yet",
  "crowdsec.noVisits.why": "CrowdSec starts checking when someone opens one of your sites.",
  "crowdsec.notAsked": "Blocking hasn't started yet",
  "crowdsec.notAsked.why":
    "Traefik gets the list of blocked addresses within a minute of starting.",
  "crowdsec.recording": "Attackers are recorded, not blocked",
  "crowdsec.notReading": "New attacks may go unnoticed",
  "crowdsec.notReading.why":
    "CrowdSec's log reader isn't running on every server that runs Traefik, so requests on those servers go unchecked.",
  "crowdsec.notUnderstood": "CrowdSec can't understand Traefik's access log",
  "crowdsec.notUnderstood.why": (n: string) =>
    `CrowdSec read ${n} ${n === "1" ? "line" : "lines"} and understood none, so new attacks go unnoticed. Set the format of Traefik's access log to JSON.`,
  "crowdsec.notUnderstood.docs": "How to change the log format",
  "crowdsec.notUnderstood.docsAnchor": "make-the-access-log-readable-for-crowdsec",
  "crowdsec.notBlocking": "New blocks don't take effect",
  "crowdsec.notBlocking.why": "Traefik isn't set up to ask CrowdSec whom to block.",
  "crowdsec.notBlocking.since": (ago: string) =>
    `Traefik last asked CrowdSec whom to block ${ago}. It should ask every minute.`,
  "crowdsec.noDecisions": "New attackers aren't blocked",
  "crowdsec.noDecisions.why": "The part of CrowdSec that decides whom to block isn't running.",
  "crowdsec.unread": "Couldn't check whether CrowdSec works",
  "crowdsec.unread.why": (answered: number, nodes: number) =>
    `CrowdSec answered on only ${answered} of ${nodes} servers.`,
  "crowdsec.none": "No address is blocked right now.",
  "crowdsec.noMatch": "No blocked addresses match",
  "crowdsec.search": "Search addresses or reasons",
  "crowdsec.more": "Only the newest are listed.",
  "crowdsec.until": (time: string) => `Block expires ${time}`,
  "crowdsec.unblock": "Unblock",
  "crowdsec.allowTitle": (address: string) => `Unblock ${address}`,
  "crowdsec.allowWhy":
    "The address can connect within a minute. CrowdSec won't block it for the time you choose.",
  "crowdsec.allowFor": "Don't block it for",
  "crowdsec.for.always": "Always",
  "crowdsec.for.1": "1 day",
  "crowdsec.for.30": "30 days",
  "crowdsec.comment": "Note",
  "crowdsec.commentHint": "Optional. For example, whose address it is.",
  "crowdsec.allowed": (address: string) => `${address} can connect within a minute`,
  "crowdsec.attacks": "Latest attacks",
  "crowdsec.hostBlocked": (n: number, host: string) =>
    `Blocked ${plural(n, "address", "addresses")} that attacked ${host}`,
  "crowdsec.hostRecorded": (n: number, host: string) =>
    `${plural(n, "address", "addresses")} attacked ${host}, recorded but not blocked`,
  "crowdsec.latestOf": (ago: string, why: string) => `Latest ${ago}: ${why}.`,
  "crowdsec.countedSince": (time: string) => `Counted since ${time}.`,
  "crowdsec.reasonNamed": (words: string, name: string) => `${words} (${name})`,
  "crowdsec.reason.exploit": "Tried a known vulnerability",
  "crowdsec.reason.passwords": "Tried many passwords",
  "crowdsec.reason.attack": "Sent an attack in a request",
  "crowdsec.reason.probing": "Scanned for pages that don't exist",
  "crowdsec.reason.tool": "Used a known attack tool",
  "crowdsec.reason.flood": "Sent too many requests",
  "components.users": "Used by",
  "components.usersDenied":
    "You don't have permission to see which services use this component. Ask a cluster administrator to remove it.",
  "components.usersUnread":
    "Couldn't read which services use this component. Refresh to try again.",
  "components.unknownDisks":
    "Some disks don't name their storage driver. If they use this component, services lose access to those files when you remove it.",
  "components.usersUnknown":
    "This component doesn't report which services use it. Services that rely on it lose this feature when you remove it.",
  "components.usedBy.services": (n: number) =>
    `${plural(n, "service", "services")} ${n === 1 ? "uses" : "use"} it`,
  "components.usedBy.databases": (n: number) =>
    `${plural(n, "database", "databases")} ${n === 1 ? "uses" : "use"} it`,
  "components.usedBy.disks": (n: number) =>
    `${plural(n, "disk", "disks")} ${n === 1 ? "uses" : "use"} it`,
  "components.usedBy.stores": (n: number) =>
    `${plural(n, "object store", "object stores")} ${n === 1 ? "uses" : "use"} it`,
  "components.usedBy.objects": (n: number) =>
    `${plural(n, "resource", "resources")} ${n === 1 ? "uses" : "use"} it`,
  "components.bundled": (by: string) => `Installed and updated by ${by}`,
  "components.bundledNext": (chart?: string) =>
    chart
      ? `It updates with Kubernetes. To change its settings, create a HelmChartConfig named ${chart}.`
      : "It updates with Kubernetes.",
  "components.byHelm": (by: string) => `Installed with ${by}`,
  "components.notOurs": "Not installed by Zeabur OSS",
  "components.helmNext": "Update and remove it the way it was installed.",
  "components.howToChange": "How to change it",
  "components.other": "Other settings and YAML",
  "components.enterAgain":
    "Secrets and changes to the YAML aren't kept when the page closes. Enter them again.",
  "components.otherRefused":
    "A value in Other settings and YAML can't be used. Correct it to continue.",
  "components.installSteps": "Install steps",
  "components.removalSteps": "Removal steps",
  "components.back": "Back",
  "components.useSettings": "Apply",
  "components.save": "Save changes",
  "components.calm": "Running services aren't affected",
  "components.rights": "Needs more permissions",
  "components.rightsAll": (name: string) =>
    `${name}'s containers can take full control of the servers.`,
  "components.rightsMore": (name: string) =>
    `${name}'s containers have fewer limits than Kubernetes recommends, but can't take full control of the servers.`,
  "components.conflictControllerNext":
    "Change the repository it syncs, or install this component with Flux or Argo CD.",
  "components.review": "Review changes",
  "components.word.unread": "Couldn't refresh progress",
  "components.verdict.needsInput": "Fill in the missing settings",
  "components.verdict.needsReview": "Changes to review",
  "components.install.resultUnknown": "Couldn't read the installation result",
  "components.change.running": "In progress",
  "components.change.failed": "Change failed",
  "components.change.resultUnknown": "Couldn't read the result",
  "components.change.done": "Complete",
  "components.update.running": "Updating",
  "components.update.failed": "Update failed",
  "components.update.resultUnknown": "Couldn't read the update result",
  "components.update.done": "Updated",
  "components.applyChanges.running": "Applying changes",
  "components.applyChanges.failed": "Couldn't apply changes",
  "components.applyChanges.resultUnknown": "Couldn't read whether the changes were applied",
  "components.applyChanges.done": "Changes applied",
  "components.remove.waiting": "Waiting for removal to finish",
  "components.remove.resultUnknown": "Couldn't read the removal result",
  "components.remove.done": "Removed",
  "components.details": "Details",
  "components.step": "Step",
  "components.check": "Health check",
  "components.target": "Waiting for",
  "components.unread": "Not readable",
  "components.next.wait": "Wait for this step to finish.",
  "components.next.changeSettings": "Check the settings and apply any corrections.",
  "components.next.input": "Fill in the required fields, then review the changes.",
  "components.next.review": "Review the remaining changes before applying them.",
  "components.next.check": "Open Details to check the current step.",
  "components.k3sGuide": "How to update K3s with Zeatend",
  "components.k3sAnchor": "upgrade-kubernetes-with-zeatend",
  "components.unreadable.release": "installation history",
  "components.unreadable.job": "installer status",
  "components.unreadable.pods": "installer replicas",
  "components.unreadable.log": "installer log (get pods/log)",
  "components.unreadable.workloads": "component workloads",
  "components.chart.check.imagePull":
    "Check that the servers can reach the image registry, then try again.",
  "components.chart.check.fieldConflict":
    "Find the tool that sets these fields in the logs, remove them there, then try again.",
  "components.chart.check.timeout":
    "Check that the servers have enough CPU, memory, and disk space, then try again.",
  "components.chart.check.chartNotFound":
    "Check that the servers can reach the Helm chart's repository, then try again.",
  "components.chart.check.other": "Look for the cause in the logs, then try again.",
  "components.chart.outsideNext":
    "If the component works again, you don't need to reinstall it. Reinstalling applies the Zeabur OSS settings.",
  "components.canClose": "You can close this panel and follow progress at the bottom of the page.",
  "components.tryingAgain": (failed: string) => `${failed}, trying again automatically`,
  "components.stepOf": (step: number, total: number) => `Step ${step} of ${total}`,
  "components.next.updateKubernetes": (version: string | null | undefined) =>
    version
      ? `Update K3s to ${version} or a later patch in the same series, then come back to apply the changes.`
      : "Update K3s, then come back to apply the changes.",
  "components.askAdmin": (items: string) =>
    `Ask a cluster administrator to check the ${items} that couldn't be read.`,
  "settings.homepage": "Home page",
  "settings.opensInNewTab": "(opens in a new tab)",
  // Objects and YAML
  "project.entry.objects": "Kubernetes objects",
  // A project's namespace
  "project.entry.settings": "Settings",
  "action.adopt": "Add to Zeabur OSS",
  "action.unadopt": "Stop showing as a project",
  "action.deleteProject": "Delete project",
  "action.forceDeleteProject": "Force delete project",
  "action.openDebugTerminal": "Open debug terminal",
  "action.openToolsTerminal": "Open kubectl terminal",
  "action.saveDetails": "Save details",
  "action.addLabel": "Add label",
  "action.saveGroup": "Save groups",
  "action.saveBuildLimits": "Save build limits",
  "title.adopt": (ns: string) => `Add ${ns} to Zeabur OSS`,
  "title.unadopt": (ns: string) => `Remove ${ns} from Zeabur OSS`,
  "title.deleteProject": (ns: string) => `Delete project ${ns}`,
  "title.forceDeleteProject": (ns: string) => `Force delete project ${ns}`,
  "title.details": (ns: string) => `${ns} details`,
  "title.buildLimits": (ns: string) => `${ns} build limits`,
  "title.reach": (project: string) => `Connections to ${project} from other projects`,
  "reach.all": "All projects",
  "reach.allHint": "Any service in the cluster can connect to the services here.",
  "reach.some": "Only allowed projects",
  "reach.someHint": "Domains and connections inside this project keep working.",
  "title.pauseAll": (ns: string) => `Pause every service in ${ns}`,
  "confirm.createProject":
    "Creates the project's namespace. Services in it may run as root but can't reach the host.",
  "confirm.adopt": "Adds the project label to the namespace. Nothing in it changes.",
  "confirm.unadopt": "The namespace stops showing as a project. Nothing in it is deleted.",
  "confirm.allowBuilds": "Allows Zeabur Builder to build in this project.",
  "confirm.adoptWithBuilds":
    "Adds the project label and allows Zeabur Builder to build in this project.",
  "confirm.unadoptWithBuilds":
    "Removes the project label and the zeabur-builder RoleBinding. Services and data stay in the namespace.",
  "confirm.deleteProject":
    "Deletes the project's namespace and everything in it, as kubectl delete namespace does. This can't be undone.",
  "confirm.forceDeleteProject":
    "Removes the finalizers that keep the project from being deleted, so Kubernetes can finish deleting it. This can't be undone.",
  "confirm.debugContainer": (pod: string) =>
    `Adds a debug container with a shell to replica ${pod}. It can see the app's processes.`,
  "confirm.debugStays":
    "It stays in the replica until the replica is replaced, for example by a restart. Kubernetes can't remove it sooner.",
  "confirm.debugReused":
    "A debug container already runs in this replica; the terminal opens in it.",
  "confirm.clusterTools":
    "Starts a temporary container with kubectl and helm. Only Zeabur OSS and cluster administrators can access it. kubectl starts in this project.",
  "confirm.toolsActsAs": (person: string) =>
    `kubectl and helm act as ${person}, with your own permissions.`,
  "confirm.toolsCredential": (minutes: number) =>
    `Your credential in it runs out in ${plural(minutes, "minute", "minutes")}; reopen the terminal for a fresh one.`,
  "confirm.toolsStops": (most: number, after: number) =>
    `It stops after ${plural(most, "minute", "minutes")} at most, and is deleted ${plural(after, "minute", "minutes")} after its last terminal closes.`,
  "confirm.toolsReused": "Your kubectl terminal is already running; it opens again.",
  "confirm.labelVolume": (claim: string) =>
    `Adds a label and an annotation to ${claim} so that only its own schedule backs it up. Nothing restarts.`,
  "confirm.details": "Saves the name, description, and icon on the namespace.",
  "confirm.skipSuggestion":
    "Everyone in the project sees the change. A skipped suggestion can be restored on the Suggestions page.",
  "confirm.warnRestricted":
    "When you review a later change, you see whether its service falls short of the Strict security standard. Services keep running.",
  "confirm.buildLimits":
    "Saves the build memory and CPU limits on the namespace. Builds that start after this use the new limits.",
  "access.title": (ns: string) => `You don't have permission to change ${ns}`,
  "access.you": "<your user name>",
  "access.ask": (ns: string) =>
    `Ask a cluster administrator for permission to patch the namespace ${ns}.`,
  "access.askManage": (ns: string) =>
    `Ask a cluster administrator for permission to patch the namespace ${ns} and to zeabur-manage it. Without zeabur-manage, the Zeabur OSS admission policy lets a patch change only the project's name, description, and icon.`,
  "access.detailsOnly":
    "With this permission you can change the project's name, description, and icon. The Zeabur OSS admission policy keeps the namespace's labels as they are.",
  "access.alsoLabels":
    "This permission also lets you change the namespace's other labels, including its Pod Security levels (pod-security.kubernetes.io/*). Kubernetes can't limit it to one label.",
  "access.role": "A ClusterRole limited to this namespace with resourceNames:",
  "access.roleLabel": "ClusterRole and binding",
  "access.orThey": "Or ask a cluster administrator to make this change in Zeabur OSS.",
  "projectSettings.description": "Description",
  "projectSettings.icon": "Icon",
  "projectSettings.tooLong": (max: number) => `Use at most ${max} characters.`,
  "projectSettings.readOnly": "You can see these but not change them.",
  "projectSettings.getAccess": "How to get access",
  "projectSettings.system":
    "Kubernetes or Zeabur OSS keeps this namespace for its own use, so it can't be a project.",
  "apiTokens.title": "API tokens",
  "apiTokens.about":
    "CI and programs use a token to work on your projects, so nobody has to sign in.",
  "apiTokens.none": "No API tokens yet",
  "apiTokens.create": "Create token",
  "apiTokens.createTitle": "Create an API token",
  "apiTokens.name": "Name",
  "apiTokens.column.expiry": "Expiry",
  "apiTokens.nameHint":
    "Say what uses it, such as github-actions. Use lowercase letters, digits, and hyphens.",
  "apiTokens.nameProblem":
    "Use lowercase letters, digits, and hyphens, up to 63 characters. Start and end with a letter or digit.",
  "apiTokens.projectsHint":
    "Choose what this token can do in each project. For work across the cluster, use an admin's own kubeconfig.",
  "apiTokens.noneChosen": "No project chosen: this token can't use any project.",
  "apiTokens.needProject": "Choose a role in at least one project.",
  "apiTokens.noProjectRoles":
    "The cluster has no project roles, so a token can't get a role. Ask a cluster administrator to upgrade the Helm chart with memberRoles.enabled=true.",
  "apiTokens.lifetime": "Lasts",
  "apiTokens.lifetimeHint":
    "This is the requested lifetime. The list shows the expiry the cluster grants when it issues the token.",
  "apiTokens.lasts": (seconds: number) =>
    seconds < 86_400
      ? plural(seconds / 3600, "hour", "hours")
      : seconds === 365 * 86_400
        ? "1 year"
        : plural(seconds / 86_400, "day", "days"),
  "apiTokens.by": (user: string) => `Created by ${user}`,
  "apiTokens.expires": (time: string) => `Expires ${time}`,
  "apiTokens.expired": (time: string) => `Expired ${time}`,
  "apiTokens.renew": "Issue new token",
  "apiTokens.renewTitle": (name: string) => `Issue a new token for ${name}`,
  "apiTokens.renewAbout":
    "Programs can use the current token until it expires. Give them the new one before then.",
  "apiTokens.renewExpired":
    "Programs that use this token can't connect until you give them the new one.",
  "apiTokens.delete": "Delete token",
  "apiTokens.deleteTitle": (name: string) => `Delete ${name}`,
  "apiTokens.deleted": (name: string) => `Deleted ${name}`,
  "apiTokens.plan.renew": (name: string) => `Issues a new token for ${name}.`,
  "apiTokens.plan.lasts": (lasts: string) =>
    `The token lasts ${lasts}, or less if the cluster sets a shorter limit.`,
  "apiTokens.plan.delete": (name: string) => `Deletes ${name} and its roles.`,
  "apiTokens.plan.keepsToken":
    "The token itself stays the same, so programs that use it need no change.",
  "apiTokens.plan.revokes": "Programs that use this token lose access immediately.",
  "apiTokens.shownTitle": (name: string) => `Token for ${name}`,
  "apiTokens.shown.lead":
    "This token is shown only once. Save it in the program that uses it, or in your CI's secrets.",
  "apiTokens.shown.copy": "Copy token",
  "apiTokens.shown.notCopied":
    "You haven't copied the token yet. It isn't shown again after you close this.",
  "apiTokens.shown.way": "How you use the token",
  "apiTokens.shown.kubectl": "kubectl or CI",
  "apiTokens.shown.request": "Call the API",
  "apiTokens.shown.copyKubeconfig": "Copy kubeconfig",
  "apiTokens.shown.download": "Download file",
  "apiTokens.shown.token": "Token",
  "apiTokens.shown.address": "Kubernetes API address",
  "apiTokens.shown.copyAddress": "Copy address",
  "apiTokens.shown.addressHint":
    "The cluster's public address is unknown. Enter the address the program connects to.",
  "apiTokens.shown.addressNeeded":
    "Enter the address first. The kubeconfig doesn't work without it.",
  "apiTokens.shown.addressProblem": "Enter an https address, such as https://203.0.113.10:6443.",
  "apiTokens.shown.notRecorded": "Couldn't save the expiry, so the list won't show it.",
  "apiTokens.shown.kubeconfig": "kubeconfig",
  "apiTokens.shown.ca": "CA certificate",
  "apiTokens.docs": "Use the token with kubectl or curl",
  "apps.title": "Connected apps",
  "apps.about": "Apps that members can sign in to",
  "apps.none": "No apps connected yet",
  "apps.connect": "Connect app",
  "apps.connectTitle": "Connect an app",
  "apps.everyone":
    "Every member can sign in to this app. Limit what they can do in the app itself.",
  "apps.usedByZeabur": "Used by Zeabur",
  "apps.onComputer": "on a person's computer",
  "apps.name": "App name",
  "apps.nameHint": "Members see this name when they sign in.",
  "apps.nameNeeded": "Enter a name of up to 128 characters.",
  "apps.where": "Where does the app run?",
  "apps.whereHint": "You can't change this later.",
  "apps.kind.server": "On a server",
  "apps.kind.serverHint": "The app gets a secret, as Grafana and Argo CD need.",
  "apps.kind.device": "In a browser or on a device",
  "apps.kind.deviceHint":
    "The app gets no secret, because anyone who uses it could read the secret.",
  "apps.addresses": "Sign-in addresses",
  "apps.addressesHint": "Called redirect URI or callback URL in the app's settings.",
  "apps.address": (n: number) => `Sign-in address ${n}`,
  "apps.addressNeeded": "Enter the address the app returns to after sign-in.",
  "apps.addAddress": "Add address",
  "apps.removeAddress": (address: string) => `Remove ${address}`,
  "apps.noAddress": "None. People sign in to it with a code.",
  "apps.clusterAccess": "Can act on the cluster",
  "apps.clusterAccessHint":
    "The app can do everything that each person who signs in can do, administrators included.",
  "apps.otherAudiencesHint":
    "This app also gets tokens for other services, so you can't change this here.",
  "apps.otherAudiences": "Other services it can access",
  "apps.homeUrl": "Home page address",
  "apps.homeUrlOptional": "Home page address (optional)",
  "apps.homeUrlHint": "The sign-in page links to it, and anyone who opens that page can see it.",
  "apps.edit": "Edit",
  "apps.editTitle": (name: string) => `Edit ${name}`,
  "apps.saved": (name: string) => `Saved ${name}`,
  "apps.plan.clusterAccess": (name: string) =>
    `${name} can act on the cluster. When an administrator signs in, it has all their permissions.`,
  "apps.plan.noClusterAccess": (name: string) =>
    `New sign-ins no longer let ${name} act on the cluster. People already signed in may keep access for a while.`,
  "apps.plan.name": (from: string, to: string) => `Renames ${from} to ${to}.`,
  "apps.plan.addAddress": (address: string) => `Sign-in can return to ${address}.`,
  "apps.plan.removeAddress": (address: string) => `Sign-in can no longer return to ${address}.`,
  "apps.plan.homeUrl": (address: string) => `Sets the home page address to ${address}.`,
  "apps.plan.noHomeUrl": "Removes the home page address.",
  "apps.secret": "Client secret",
  "apps.secretHint": "Lost the secret? Replace it with a new one.",
  "apps.replace": "Replace secret",
  "apps.replaceTitle": (name: string) => `Replace the secret of ${name}?`,
  "apps.replaceConsequence": (name: string) =>
    `The old secret stops working at once. No one can sign in to ${name} until it has the new one.`,
  "apps.disconnect": "Disconnect",
  "apps.disconnectHint": "After this, members can't sign in to it with Zeabur.",
  "apps.disconnectTitle": (name: string) => `Disconnect ${name}?`,
  "apps.disconnectConsequence": (name: string) =>
    `Members can no longer sign in to ${name} with Zeabur.`,
  "apps.disconnectStays": (name: string) =>
    `${name} and its data stay. People already signed in may keep access for a while.`,
  "apps.disconnected": (name: string) => `Disconnected ${name}`,
  "apps.shown.connected": (name: string) => `${name} is connected`,
  "apps.shown.replaced": (name: string) => `New secret for ${name}`,
  "apps.shown.lead": (name: string) => `Copy these into the sign-in settings of ${name}.`,
  "apps.shown.once": "The secret is shown only once.",
  "apps.shown.notCopied":
    "You haven't copied the secret yet. After you close this, you can only replace it.",
  "apps.shown.issuer": "Issuer URL",
  "apps.shown.clientId": "Client ID",
  "apps.shown.copy": (what: string) => `Copy ${what}`,
  "tokenRights.title": "Permissions that differ from the roles",
  "tokenRights.cluster": "the whole cluster",
  "tokenRights.see": "view services and their status",
  "tokenRights.deploy": "deploy and change services",
  "tokenRights.readLogs": "read logs",
  "tokenRights.readSecrets": "read secret values",
  "tokenRights.runCommands": "run commands in containers",
  "tokenRights.giveRights": "give permissions to others",
  "tokenRights.more.outside": (acts: string[], where: string) =>
    `Can also ${new Intl.ListFormat("en").format(acts)} in ${where}, granted outside Zeabur OSS.`,
  "tokenRights.more.changed": (acts: string[], where: string) =>
    `Can also ${new Intl.ListFormat("en").format(acts)} in ${where}, beyond what its roles grant.`,
  "tokenRights.missing": (acts: string[], where: string) =>
    `Can't ${new Intl.ListFormat("en", { type: "disjunction" }).format(acts)} in ${where}, although its role allows it.`,
  "tokenRights.other": (where: string) =>
    `Has other permissions in ${where}, granted outside Zeabur OSS.`,
  "tokenRights.groups": (bindings: string) => `Through a group it is in: ${bindings}`,
  "tokenRights.unread": "You need more permissions to check what this token can really do.",
  "tokenRights.notChecked": (n: number) =>
    `${plural(n, "more project was", "more projects were")} not checked.`,
  "projectSettings.name": "Name",
  "projectSettings.nameHint": (ns: string) =>
    `Leave empty to show ${ns}. A new name doesn't change domains or connections between services.`,
  "projectSettings.details": "Name and description",
  "projectSettings.noDescription": "No description yet",
  "projectSettings.descriptionExample": "For example: storefront and admin of the online shop",
  "projectSettings.edit": "Edit",
  "projectSettings.editOf": (s: string) => `Edit: ${s}`,
  "projectSettings.save": "Save changes",
  "projectSettings.who": "Who can use it",
  "projectSettings.members": (n: number) => plural(n, "member", "members"),
  "projectSettings.membersUnread": "Couldn't read the members",
  "projectSettings.manageMembers": "Manage members",
  "projectSettings.seeMembers": "View members",
  "projectMembers.add": "Add member",
  "projectMembers.addTo": (project: string) => `Add a member to ${project}`,
  "projectMembers.added": (name: string, project: string) => `Added ${name} to ${project}`,
  "projectMembers.member": "Member",
  "projectMembers.pick": "Pick a member",
  "projectMembers.noMatch": "No members match",
  "projectMembers.everyone": "All members can already use this project.",
  "projectMembers.notYet": "Not a member yet?",
  "projectMembers.role": "Role",
  "projectMembers.tokens": "API tokens that can use this project",
  "projectSettings.notify": "Notify when something goes wrong",
  "projectSettings.advanced": "Advanced",
  "projectSettings.reach": "Connections from other projects",
  "projectSettings.reachAll": "Every project can connect to the services here",
  "projectSettings.reachSome": (s: string) => `Only ${s} can connect to the services here`,
  "projectSettings.reachNone": "No other project can connect to the services here",
  "projectSettings.build": "Build resources",
  "projectSettings.buildDefault": "Uses the default limit",
  "projectSettings.buildAtMost": (list: string[]) =>
    `Each build uses at most ${new Intl.ListFormat("en").format(list)}`,
  "projectSettings.memoryOf": (s: string) => `${s} GiB of memory`,
  "projectSettings.cpuOf": (s: string) => `${s} CPU ${s === "1" ? "core" : "cores"}`,
  "projectSettings.buildAuto": "Use the default limit",
  "projectSettings.buildAutoHint": "Right for most projects",
  "projectSettings.buildCustom": "Set a limit",
  "projectSettings.buildCustomHint":
    "Use this when builds run out of memory or slow down other services.",
  "projectSettings.buildWhen": "Applies from the next build",
  "projectSettings.buildEmpty": "Default",
  "projectSettings.namespace": "Namespace",
  "projectSettings.namespaceHint": "Needed for kubectl. Once created, it can't be changed.",
  "projectSettings.stop": "Stop using the project",
  "projectSettings.buildTooLarge": (max: string) => `The largest server only has ${max}`,
  "projectSettings.buildMost": (max: string) => `At most ${max}`,
  "projectSettings.buildInvalid": "Enter a number above 0.",
  "projectSettings.pauseAll": "Pause all services",
  "projectSettings.pauseAllHint": "Services stop until you resume them.",
  "projectSettings.pauseUnread": (what: string) =>
    `Couldn't read ${what}, so the services can't be paused now.`,
  "projectSettings.restartUnread": (what: string) => `Couldn't read ${what}.`,
  "projectSettings.unreadServices": "services",
  "projectSettings.unreadDatabases": "databases",
  "projectSettings.unreadStores": "object storage",
  "projectSettings.unreadScaling": "scaling rules",
  "projectSettings.nothingToPause": "No service here can be paused now",
  "projectSettings.pause": "Pause",
  "project.menu": "More actions for this project",
  "project.viewBackups": "View backups",
  "project.viewSuggestions": "View suggestions",
  "project.backupsFailing": (n: number) =>
    n === 1 ? "A backup is failing" : `${n} backups are failing`,
  "project.andEverythingIn": (name: string) => `everything in ${name}`,
  "project.everythingIn": (name: string) => `Everything in ${name}`,
  "project.andWholeProject": "the whole project",
  "project.lastRun": (time: string) => `last backup attempt: ${time}`,
  "services.moreDomains": (n: number) => (n === 1 ? "1 more domain" : `${n} more domains`),
  "restartAll.recreate": (names: string) =>
    `${names} will stop, then start again, and be offline in between.`,
  "restartAll.one": (names: string) =>
    `${names} will be offline while the only replica is replaced.`,
  "restartAll.node": (names: string) => `${names} will be briefly offline on each server.`,
  "restartAll.gap": (names: string) =>
    `${names} can stop all replicas at once, so requests may fail until new ones are ready.`,
  "restartAll.scratch": (names: string) => `Temporary files of ${names} will be deleted`,
  "restartAll.scratchPaths": (paths: string) => `Files in ${paths} aren't kept.`,
  "serviceMenu.usage": "View usage",
  "serviceMenu.moveHint": "This only changes the group. The services keep running.",
  "serviceMenu.move": "Move to group",
  "serviceMenu.moveTitle": (n: number) =>
    n === 1 ? "Move 1 service to a group" : `Move ${n} services to a group`,
  "serviceMenu.current": "Current group",
  "serviceMenu.rename": "Rename group",
  "serviceMenu.tab": "Open in a new tab",
  "serviceMenu.select": "Select",
  "serviceMenu.clear": "Clear selection",
  "serviceMenu.restart": (n: number) => (n === 1 ? "Restart 1 service" : `Restart ${n} services`),
  "serviceMenu.taken": "This name is already in use. Choose another one.",
  "serviceMenu.scheduled": "It still runs on schedule.",
  "serviceMenu.job": "Runs once.",
  "serviceMenu.paused": "Paused. Resume it first.",
  "serviceMenu.noReplicas": "Set to 0 replicas.",
  "serviceMenu.nothing": "No services to restart",
  "serviceMenu.stays": (names: string, group: string) =>
    `Databases can't change groups. ${names} will stay in the group ${group}.`,
  "serviceMenu.selected": (n: number) =>
    n === 1 ? "1 service selected" : `${n} services selected`,
  "serviceMenu.hidden": (n: number) => `(${n} hidden)`,
  "serviceMenu.skipped": (name: string) => `${name} won't restart`,
  "serviceMenu.failed": (name: string) => `Couldn't restart ${name}.`,
  "restartAll.noCheck": (names: string) =>
    `${names} will restart without a readiness check. Some requests may fail while new replicas start.`,
  "restartAll.checked": (names: string) =>
    `${names} will keep the old replica until the new one is ready.`,
  "restartAll.idle": (names: string) =>
    `${names} will use the new settings at the next start. No replicas run now.`,
  "restartAll.rolling": (names: string) =>
    `${names} will stay online while replicas are replaced in batches.`,
  "projectSettings.restartAll": "Restart all services",
  "projectSettings.shown": "Shown as a project",
  "projectSettings.remove": "Remove from Zeabur OSS",
  "projectSettings.removeHint": "Services keep running. They just stop showing here.",
  "projectSettings.removeAction": "Remove",
  "projectSettings.delete": "Delete project",
  "projectSettings.deleteHint": "Deletes every service, disk, and setting for good.",
  "pauseAll.stops": (n: number) => `${plural(n, "service", "services")} will stop.`,
  "pauseAll.stopsDomains": (n: number) =>
    `${plural(n, "service", "services")} will stop, and their domains won't open.`,
  "pauseAll.settingsStay": "Settings stay",
  "pauseAll.keepsHint": "Resume each service on its own page later.",
  "pauseAll.scheduled": (s: string, n: number) =>
    `${s} still ${n === 1 ? "runs" : "run"} on schedule`,
  "pauseAll.scheduledHint": "To stop it, pause its schedule in the service's settings.",
  "pauseAll.managed": (s: string) => `${s} won't be paused`,
  "pauseAll.scaled": (names: string) =>
    `Can't pause ${names} here because scaling rules control the replica count.`,
  "pauseAll.managedHint": (s: string) => `${s} manages it and would start it again.`,
  "pauseAll.others": (s: string, n: number) => `${s} ${n === 1 ? "keeps" : "keep"} running`,
  "pauseAll.othersHint": "This kind of service can't be paused from here.",
  "unadopt.runs": "Services keep running, and their domains still open.",
  "unadopt.others": "Other members won't see this project either",
  "unadopt.back": "You can add it again later from Projects",
  "deletion.intro": "This can't be undone.",
  "projectSettings.deleteAction": "Delete",
  "icon.folder": "Folder",
  "icon.globe": "Globe",
  "icon.storefront": "Shop",
  "icon.rocket": "Rocket",
  "icon.cube": "Cube",
  "icon.database": "Database",
  "icon.cloud": "Cloud",
  "icon.code": "Code",
  "icon.terminal": "Terminal",
  "icon.chart": "Chart",
  "icon.chat": "Chat",
  "icon.book": "Book",
  "icon.flask": "Flask",
  "icon.game": "Game",
  "icon.heart": "Heart",
  "icon.briefcase": "Briefcase",
  "objects.traffic": "Traffic",
  "objects.running": "Running",
  "objects.variablesAndFiles": "Variables and files",
  "objects.maintenance": "Maintenance page",
  "objects.maintenanceWhy": "Shows the maintenance page to visitors",
  "objects.allHosts": "All hosts",
  "objects.unlinked": "No other objects are linked to this one.",
  "objects.pick": "Select a service to see the objects it is made of",
  "objects.search": "Search by name or kind, such as Ingress",
  "objects.services": "Services",
  "objects.unplaced": "Not part of any service",
  "objects.found": "Search results",
  "objects.foundOf": (kind: string, root: string) => `${kind}, part of ${root}`,
  "objects.byKind": "See all objects by kind",
  "objects.all": "All objects",
  "objects.list": (root: string) => `Objects of ${root}`,
  "objects.back": "Kubernetes objects",
  "objects.login": (name: string) => `Login for ${name}`,
  "objects.loginOwn": "Username and password for this database",
  "objects.loginOf": (root: string, name: string) => `${root} signs in to ${name} with it`,
  "objects.madeBy": (maker: string) => `Created by ${maker}`,
  "objects.partOf": (root: string) => `Part of ${root}`,
  "objects.missing": "Doesn't exist",
  "objects.unknown": "Couldn't be read",
  "objects.is.domain": "Domain",
  "objects.why.domain": "Sends traffic from a domain to the private address",
  "objects.is.address": "Private address",
  "objects.why.address": "Spreads traffic across the replicas",
  "objects.is.runs": "Run settings",
  "objects.why.runs": "Sets the image, the number of replicas, and resource limits",
  "objects.why.schedule": "Sets when it runs and which image it uses",
  "objects.why.job": "Sets the image it runs",
  "objects.is.database": "Database settings",
  "objects.why.database": "Sets the version, the number of replicas, and the disk size",
  "objects.is.storage": "Object storage settings",
  "objects.why.storage": "Sets the number of replicas and the disk size",
  "objects.is.variables": "Variables",
  "objects.why.variables": (root: string) => `Environment variables only ${root} uses`,
  "objects.is.sharedVariables": "Shared variables",
  "objects.why.sharedVariables": "Environment variables several services use",
  "objects.is.files": "Config files",
  "objects.why.files": (root: string) => `Files mounted into ${root}`,
  "objects.is.config": "Configuration",
  "objects.why.config": "Settings kept apart from the image",
  "objects.is.registryLogin": "Registry login",
  "objects.why.registryLogin": "Downloads private images",
  "objects.is.secretVariables": "Secret variables",
  "objects.why.secretVariables": (root: string) => `Passwords and keys ${root} uses`,
  "objects.is.secretFiles": "Secret files",
  "objects.why.secretFiles": (root: string) => `Passwords and keys mounted into ${root}`,
  "objects.is.certificate": "HTTPS certificate",
  "objects.why.certificate": "Certificate for the domain",
  "objects.is.secret": "Secret",
  "objects.why.secret": "Holds passwords and keys",
  "objects.is.disk": "Disk",
  "objects.why.disk": "Keeps data across restarts",
  "objects.is.backup": "Backup",
  "objects.why.backup": "Record of one backup",
  "objects.is.backupSchedule": "Backup schedule",
  "objects.why.backupSchedule": "Sets when to back up",
  "objects.is.restore": "Restore",
  "objects.why.restore": "Record of a restore from a backup",
  "objects.is.scaling": "Autoscaling",
  "objects.why.scaling": "Adds and removes replicas as usage changes",
  "objects.is.availability": "Replicas kept during maintenance",
  "objects.why.availability": "Replicas that keep running while a server is maintained",
  "objects.unplaced.notReferenced": "no service uses it",
  "objects.unplaced.namesNothing": "it points to nothing",
  "objects.unplaced.selectsNothing": "its selector matches nothing",
  "objects.unplaced.missing": (what: string) => `${what}, which it needs, doesn't exist`,
  "objects.unplaced.onlyTiedTo": (what: string) =>
    `only ${what} is related to it, and that belongs to no service either`,
  "objects.unplaced.unread": (what: string) =>
    `${what} couldn't be read, so its service isn't known`,
  "objects.unplacedRow": (kind: string, why: string) => `${kind}, ${why}`,
  "objects.pointsTo": (field: string, what: string) => `${what}, linked through ${field}`,
  "objects.namedIn": (holder: string, field: string) => `${holder}, linked through its ${field}`,
  "objects.relations": (n: number) => (n === 1 ? `${n} relation` : `${n} relations`),
  "objects.shared": (names: string) => `Also used by ${names}. Changes here apply there too.`,
  "objects.generated.banner": (maker: string) =>
    `Created by ${maker}, which overwrites direct changes.`,
  "objects.goTo": (what: string) => `Go to ${what}`,
  "objects.viewOnly": "Read-only",
  "objects.hasError": "Has errors",
  "objects.edited": "Edited",
  "objects.unchecked":
    "This kind's fields couldn't be read, so typos aren't marked while you type. The cluster still checks your changes before they apply.",
  "objects.belongsNowhere": (why: string) => `This object isn't part of any service: ${why}.`,
  "objects.copyYaml": "Copy YAML",
  "objects.showStatus": "Show status",
  "objects.replica": "Replica",
  "objects.noObjects": "This project has no services yet",
  "objects.gone": (name: string) => `${name} no longer exists`,
  "objects.editedCount": (n: number) => (n === 1 ? `${n} object edited` : `${n} objects edited`),
  "objects.editMany": (n: number) => `Edit ${n} objects`,
  "objects.discardOne": "Discard edits to this object",
  "objects.errorIn": (what: string) => `${what} has an error`,
  "yaml.lineIs": (line: number, what: string) => `Line ${line}: ${what}`,
  "yaml.goToLine": (line: number) => `Go to line ${line}`,
  "yaml.replaceWith": (text: string) => `Change to ${text}`,
  "yaml.meant": (text: string) => `Did you mean ${text}?`,
  "yaml.syntax": "The YAML can't be read here",
  "yaml.syntaxHint": "Check the indentation, colons, and quotes.",
  "yaml.unknown": (field: string) => `${field} isn't a field here`,
  "yaml.required": (field: string) => `${field} is required`,
  "yaml.wrongType": (field: string, type: string) => `${field} must be ${type}`,
  "yaml.quoted": "Remove the quotation marks",
  "yaml.notAllowed": (field: string, value: string) => `${field} can't be ${value}`,
  "yaml.allowed": (values: string) => `Choose from ${values}`,
  "yaml.missingObject": (what: string) => `This project has no ${what}`,
  "yaml.missingService":
    "The Ingress can't send traffic to this Service. Use an existing name or create the Service first.",
  "yaml.missingHint":
    "Containers that need this object can't start. Use an existing name or create the object first.",
  "yaml.refused": "The cluster refused this change",
  "yaml.at": (what: string, line: number) => `${what}, line ${line}`,
  "yaml.type.string": "text",
  "yaml.type.integer": "a whole number",
  "yaml.type.number": "a number",
  "yaml.type.boolean": "true or false",
  "yaml.type.object": "a group of fields",
  "yaml.type.array": "a list",
  "objects.filter": "Filter objects",
  "objects.generated": "Generated",
  "objects.count": (n: number) => plural(n, "object", "objects"),
  "objects.other.title": "Other resources",
  "objects.other.description":
    "Objects that belong to no service, database, or disk, with the columns kubectl get shows.",
  "objects.other.state": "State",
  "objects.none": "This project has no objects",
  "objects.noMatch": (query: string) => `No objects match “${query}”`,
  "objects.owner": (kind: string) => `Managed by ${kind}`,
  "objects.empty": "Empty",
  "objects.scanning": "Scanning…",
  "objects.refresh": "Refresh",
  "objects.denied": "No access",
  "objects.pin": (kind: string) => `Pin ${kind}`,
  "objects.unpin": (kind: string) => `Unpin ${kind}`,
  "object.conditions": "Conditions",
  "object.controls": "Objects it manages",
  "object.status": "Status",
  "object.noStatus": "This object reports no status.",
  "object.moreStatus": (fields: string) => `Other fields: ${fields}`,
  "object.statusLabel": (name: string) => `Status of ${name}`,
  "create.button": "Create",
  "create.title": (project: string) => `Create in ${project}`,
  "create.palette": (project: string) => `Create in ${project}…`,
  "create.examplesUnread": "Couldn't load the examples. You can still write YAML.",
  "create.templateAdd": "Insert example",
  "create.common": "Common kinds",
  "create.custom": "Custom resources",
  "create.more": "Other kinds you may create",
  "create.documents": (n: number) => plural(n, "document", "documents"),
  "create.editor": "YAML to create",
  "create.review": "Review changes",
  "create.empty": "Write the objects as YAML, or insert an example.",
  "create.inOrder": "In the order written",
  "create.inOrderHint":
    "The review shows the order they are created in: config files, secrets, disks, and service accounts first, then Services, then workloads, then the rest.",
  "create.docLine": (document: number, line: number) => `Document ${document}, line ${line}`,
  "create.docLineField": (document: number, line: number, field: string) =>
    `Document ${document}, line ${line}, ${field}`,
  "create.showInYaml": "Show in YAML",
  "create.notes": (n: number) => plural(n, "note", "notes"),
  "create.found.rights": (kind: string, project: string) =>
    `Your permissions don't seem to allow creating ${kind} in ${project}. The review asks the cluster.`,
  "create.planOne": (kind: string, name: string) => `Create ${kind} ${name}`,
  "create.planMany": (n: number, project: string) => `Create ${n} objects in ${project}`,
  "create.createsMany": (n: number, list: string) =>
    `Creates ${n} objects, one after another: ${list}.`,
  "create.noTransaction":
    "Kubernetes has no undo across objects: if one is refused, the ones before it stay, and you can delete exactly those.",
  "create.buttonMany": (n: number) => `Create ${n} objects`,
  "create.deleteCreated": (n: number) => `Delete the ${n} just created`,
  "create.cleanupTitle": (n: number) =>
    n === 1 ? "Delete the object just created" : `Delete the ${n} objects just created`,
  "tab.yaml": "YAML",
  "yaml.label": (name: string) => `YAML of ${name}`,

  // Plans
  "plan.planning": "Checking changes…",
  "plan.apply": "Apply",
  "plan.applying": "Applying…",
  "plan.cancel": "Cancel",
  "plan.back": "Back",
  "plan.replan": "Review again",
  // What an apply that stopped part way had done
  "effects.title": (title: string) => `Not finished: ${title}`,
  "effects.unknownTitle": (title: string) => `Can't tell if applied: ${title}`,
  "effects.unknown": "There was no response, so this change may or may not be applied.",
  "effects.list": "What was done",
  "effects.done.create": "Created",
  "effects.done.patch": "Changed",
  "effects.done.delete": "Deletion requested",
  "effects.done.write": "Written",
  "effects.refused.create": "Not created",
  "effects.refused.patch": "Not changed",
  "effects.refused.delete": "Not deleted",
  "effects.refused.write": "Not written",
  "effects.uncertain.create": "May have been created",
  "effects.uncertain.patch": "May have been changed",
  "effects.uncertain.delete": "Deletion may have been requested",
  "effects.uncertain.write": "May have been written",
  "effects.uncertainNext":
    "The connection dropped before the cluster answered. A new review reads the object from the cluster again.",
  "effects.notSent": (names: string[]) => `Not started: ${names.join(", ")}`,
  "effects.review": "Review what's left",
  "effects.others": "Skip and continue",
  "effects.left.create": (names: string) => `Create ${names}.`,
  "effects.left.change": (names: string) => `Change ${names}.`,
  "effects.left.delete": (names: string) => `Delete ${names}.`,
  "effects.leftTitle": (n: number) => `${plural(n, "change", "changes")} left to apply`,
  "effects.apply": "Apply the rest",
  "effects.nothingLeft": "Nothing is left to change.",
  "effects.finish": "Done",
  "effects.now.made": (name: string) =>
    `The change to ${name} did reach the cluster, so it isn't in this plan.`,
  "effects.now.notMade": (name: string) =>
    `${name} is as it was when you reviewed it, so its change is in this plan again.`,
  "effects.now.replaced": (name: string) =>
    `${name} was deleted and created again after your review. Check that this plan still fits the new one.`,
  "effects.now.exists": (name: string) =>
    `${name} is in the cluster now, but it's unclear whether you or someone else created it. Check it first, and leave it out here if it's what you want.`,
  "effects.now.unsure": (name: string) =>
    `${name} has changed since your review, but it's unclear whether your change or someone else's caused it. Check it before applying again.`,
  "effects.now.unread": (name: string) =>
    `There is still no way to tell whether the change to ${name} reached the cluster.`,
  "plan.replanned": "Something changed after you reviewed this. Review it again.",
  "plan.replannedAdded": (names: string) => `New this time: ${names}`,
  "plan.replannedDropped": (names: string) => `No longer included: ${names}`,
  "plan.details": "Technical details",
  "plan.expiresIn": (time: string) => `Expires in ${time}`,
  "plan.expired": "Expired",
  "plan.warnings": "Before you apply",
  "plan.kubeWarnings": "What Kubernetes said",
  "plan.kubeWarning": (objects: string) =>
    `Kubernetes has a warning about ${objects}. It doesn't block this change.`,
  "plan.owners": "Fields owned by",
  "plan.when": (tool: string) =>
    tool === "Helm"
      ? "the next Helm upgrade"
      : tool === "kubectl"
        ? "the next kubectl apply"
        : `the next ${tool} sync`,
  "plan.toolSkipped": (names: string, count: number, tool: string, when: string) =>
    `Leaves out ${names}: ${tool} manages ${count === 1 ? "it" : "them"}, and ${when} would undo the change.`,
  "plan.toolPutBack": (when: string, paths: string, object: string) =>
    `${when.charAt(0).toUpperCase()}${when.slice(1)} puts back ${paths} on ${object}.`,
  "plan.diff": "YAML diff",
  "plan.create": "New",
  "plan.delete": "Deleted",
  "plan.typeName": (name: string) => `Type ${name} to confirm`,
  "plan.fillName": "Fill in the name",
  "plan.added": "added",
  "plan.removed": "removed",
  "plan.changed": "changed",
  "plan.exists": "Exists",
  "plan.hidden": "hidden",
  "plan.filter": "Filter changes",
  "plan.noMatch": "No change matches.",
  "plan.showAll": (n: number) => `Show all ${n}`,
  "plan.ownedChoice": "Delete with the service",
  "plan.ownedChoiceHint":
    "The objects Zeabur OSS created are selected. Before you select others, check that no app uses them, for example through the Kubernetes API.",
  "plan.namedDisks": "Other disks with a matching name",
  "plan.namedDisksHint":
    "They aren't in use here and may hold the data of an older database or store of the same name. Select a disk to delete it too.",
  "plan.ownedChoiceData": "holds data",
  "plan.alsoRestart": (count: number): string =>
    count === 1 ? "Restart it too" : "Restart them too",
  "plan.restartByItself": "Restart automatically next time",
  "plan.differentFields": "Fields that differ from the template",
  "plan.differentFieldsBody":
    "Usually you changed them after deploying. Each keeps its current value unless you choose the template's.",
  "plan.fieldNow": (value: string) => `Now: ${value}`,
  "plan.fieldTemplate": (value: string) => `Template: ${value}`,
  "plan.fieldKept": (manager: string) => `Set by ${manager}. The upgrade keeps this value.`,
  "plan.fieldTaken": (manager: string) =>
    `Set by ${manager}. The upgrade uses the template's value.`,
  "plan.useTemplate": "Use the template's value",
  "plan.keepCurrent": "Keep the current value",
  "plan.useTemplateAll": "Use the template's values for all",
  "plan.keepCurrentAll": "Keep all current values",
  "plan.other": "Other fields",
  "plan.field.size": "Size",
  "plan.col.field": "Field",
  "plan.col.before": "Before",
  "plan.col.after": "After",
  "plan.col.service": "Service",
  "plan.col.replicas": "Replicas",
  "plan.col.effect": "Effect",
  "plan.fact.removed": (n: number) => `${n} removed`,
  "plan.fact.changed": (n: number) => `${n} changed`,
  "plan.fact.added": (n: number) => `${n} added`,
  "plan.fact.replicas": (from: number, to: number) =>
    `${from} → ${plural(to, "replica", "replicas")}`,
  "plan.fact.rolls": "replaced one at a time",
  "plan.fact.staysUp": "stays up",
  "plan.fact.downBriefly": "down briefly",
  "plan.fact.stops": "stops serving",
  "plan.outcome.stops.label": "Stop serving",
  "plan.outcome.stops.count": (n: number) => `${n} ${n === 1 ? "stops" : "stop"} serving`,
  "plan.outcome.down.label": "Down while restarting",
  "plan.outcome.down.count": (n: number) => `${n} down briefly`,
  "plan.outcome.rolls.label": "Replaced one at a time",
  "plan.outcome.rolls.count": (n: number) => `${n} replaced one at a time`,
  "plan.outcome.starts.label": "Start",
  "plan.outcome.starts.count": (n: number) => `${n} ${n === 1 ? "starts" : "start"}`,
  "plan.outcome.up.label": "Stay up",
  "plan.outcome.up.count": (n: number) => `${n} ${n === 1 ? "stays" : "stay"} up`,
  "plan.effect.recreate": "Stops every replica, then starts new ones",
  "plan.effect.onDelete": "Waits until its replicas are deleted",
  "plan.effect.dataStays": "Data stays on its disk",
  "plan.cost.dataStaysOne": (name: string, paths: string) =>
    `The data of ${name} in ${paths} stays on its disk.`,
  "plan.cost.dataStays": (n: number) =>
    n === 1
      ? "Data on the disk stays."
      : `Data stays on the disks of the ${n} services that have one.`,
  "plan.cost.undo": "After applying the change, select Undo to restore the previous replica count.",
  "risk.scaleToZero": (names: string, n: number) =>
    `${names} ${n === 1 ? "stops" : "stop"}: nothing serves ${n === 1 ? "it" : "them"} until scaled up again.`,
  "risk.deletesKeys": "A deleted value can't be restored here.",
  "risk.rollback":
    "Changes to the image, variables, resources, and other settings made after that revision are undone.",
  "risk.storage":
    "A disk can't shrink once it grows, and changing its mount path replaces the replicas.",
  "risk.removesDomain": "Requests to a removed domain no longer reach this project.",
  "risk.opensPort": "Anyone on the internet can connect to it without a password from Zeabur OSS.",
  "risk.deletes": "Deleting can't be undone.",
  "warn.rightsMissing": (rights: string) =>
    `You don't have the permissions this change needs (${rights}), so the cluster may refuse it. Ask a cluster administrator for them.`,
  "warn.podSecurity": (names: string, count: number, level: string, before: boolean) =>
    before
      ? `${names} already fell short of the ${level} security standard before this change.`
      : `${names} ${count === 1 ? "falls" : "fall"} short of the ${level} security standard.`,
  "warn.podSecurityAllowed":
    "This project doesn't require it. To meet the standard, change Security in the service's Settings.",
  "warn.podSecurityRefused": (level: string) =>
    `This project requires ${level}, so new replicas won't start. Change Security in the service's Settings first.`,
  "warn.recreated": (names: string, tool: string) =>
    `${tool} manages ${names}: it may create them again after the deletion.`,
  "warn.removesFinalizers": (names: string) => `Removes the finalizers from ${names}.`,
  "warn.cleanupSkipped":
    "These objects' controllers can't clean up what they made outside the cluster, such as a backup in object storage or a cloud disk.",
  "warn.kubernetesFinalizers":
    "Some of these finalizers belong to Kubernetes, and their controller is still running. They usually stay because a replica still uses the disk or a server is down. Deal with that replica or server first. Removing the finalizers can leave a PersistentVolume or disk behind.",
  "warn.restartNeeded": (names: string) => `Takes effect after a restart: ${names}.`,
  "warn.reloaderRestarts": (names: string) => `Reloader restarts ${names}.`,
  "warn.reloaderMayRestart": (names: string) =>
    `If the cluster runs Reloader, it restarts ${names}. Otherwise, restart the services to use the new values.`,
  "warn.someNodes": (name: string, others: string, selected: boolean) =>
    selected
      ? `${name} doesn't run on this cluster's ${others} servers. Its replicas run on the other servers only.`
      : `${name} doesn't run on this cluster's ${others} servers, and some of its replicas don't pick servers by architecture. They can land on those servers and fail to start.`,
  "warn.tlsHostChanged": (host: string, route: string) =>
    `${route} lists the old host for HTTPS; ${host} needs a new certificate.`,
  "warn.httpsCertificate": (host: string, issuer: string) =>
    `${host} uses HTTPS: cert-manager (${issuer}) issues its certificate after you apply.`,
  "warn.httpOnlyNoIssuer": (host: string) =>
    `${host} is HTTP only. An administrator can name a cert-manager issuer to make new domains HTTPS.`,
  "warn.httpOnlyElsewhere": (host: string, route: string) =>
    `${host} is HTTP only: ${route}'s certificates don't come from cert-manager, so add ${host} where they're made.`,
  "warn.nodeCapacityUnknown":
    "The server list didn't load, so the build limits weren't compared with it. A build that needs more than your largest server keeps waiting.",
  "warn.buildsUnknown": "No permission to list all builds",
  "warn.buildsUnknownHint":
    "This service's build settings may stay behind. Ask a cluster administrator to delete them.",
  "warn.gatewaysUnknown":
    "The Gateway list didn't load, so this domain wasn't matched to a listener. After applying, open the domain in a browser to see if it works.",
  "warn.builderRoleUnknown":
    "Couldn't read Zeabur Builder's permissions, so they stay as they are.",
  "warn.buildsPermissionDenied": "An administrator must allow builds in this project.",
  "warn.networkPolicyUnknown":
    "The namespace didn't load, so this plan adds no network isolation and other projects can reach these services. Refresh and try again to add it.",
  "warn.configNotRolledBack": (workload: string) =>
    `${workload} reads config files or secrets: a rollback leaves their contents as they are.`,
  "warn.storageClassUnknown": (claim: string) =>
    `Couldn't read the StorageClass of the disk (${claim}). The cluster decides whether it can grow.`,
  "warn.readWriteOnceShared": (workload: string) =>
    `${workload} runs several replicas, but the disk can be used on one server only. Replicas on other servers won't start.`,
  "warn.readWriteOncePodShared": (workload: string) =>
    `${workload} runs several replicas, but the disk (ReadWriteOncePod) serves one replica at a time. The others won't start.`,
  "warn.deletesDependents": (owner: string, names: string) =>
    `Also deletes what ${owner} owns: ${names}.`,
  "warn.deletesOwned": (owner: string, names: string) =>
    `Also deletes what was made for ${owner}: ${names}.`,
  "warn.staysShared": (object: string, names: string) =>
    `${object} stays: it is also used by ${names}.`,
  "warn.staysRoute": (object: string) =>
    `${object} stays because it also sends traffic to another backend that stays.`,
  "warn.staysControlled": (object: string, owner: string) =>
    `${object} stays: it belongs to ${owner}.`,
  "warn.staysManaged": (object: string, tool: string) => `${object} stays: ${tool} manages it.`,
  "warn.staysRouteUses": (object: string, route: string) =>
    `${object} stays: ${route} stays and uses it.`,
  "warn.staysNotSelected": (object: string) => `${object} stays: not selected.`,
  "warn.staysDatabase": (object: string, database: string) =>
    `${object} stays: ${database} uses it.`,
  "warn.madeUnlisted": (resources: string, label: string) =>
    `No permission to list ${resources}. After deletion, ask a cluster administrator to run kubectl get ${resources} -l ${label} in the project's namespace to find remaining objects.`,
  "warn.podReplaced": (pod: string, owner: string) =>
    `${owner} starts a new replica in place of ${pod}.`,
  "warn.claimDataDeleted": (claim: string, _volume: string) =>
    `The files on disk ${claim} are deleted with it.`,
  "warn.claimDataRetained": (claim: string, volume: string) =>
    `The files on disk ${claim} aren't deleted. They stay in the cluster as ${volume} until an administrator removes them.`,
  "warn.claimDataUnlessRetained": (claim: string) =>
    `Couldn't read the reclaim policy of disk ${claim}. Its files are deleted too unless the policy is Retain. Copy out any files you want to keep.`,
  "warn.stillUsed": (name: string, names: string, count: number) =>
    `${names} still ${count === 1 ? "reads" : "read"} ${name}: new replicas won't start without it.`,
  "warn.storeUsed": (name: string, names: string, count: number) =>
    `${names} ${count === 1 ? "uses" : "use"} ${name} and will lose access to the files.`,
  "warn.usersUnread": (name: string, resources: string) =>
    `Couldn't read ${resources}, so more services may use ${name}, and some of its objects may stay after deletion. Ask someone who can read them to check first.`,
  "warn.keyElsewhere": (projects: string) =>
    `The key is also stored in ${projects}. Check the services there before you delete it.`,
  "warn.claimStillMounted": (name: string, names: string, count: number) =>
    `${names} still ${count === 1 ? "mounts" : "mount"} the disk (${name}): Kubernetes removes it once no replica uses it.`,
  "warn.ingressOpened": (names: string, count: number) =>
    `No longer isolated: ${names} ${count === 1 ? "accepts" : "accept"} traffic from anywhere.`,
  "warn.egressOpened": (names: string) => `No longer limited: ${names} can send traffic anywhere.`,
  "warn.connectionsOpened": (pairs: string) => `Allowed again: ${pairs}.`,
  // Confirmations
  "confirm.restartRoot": (name: string) =>
    `The replicas of ${name} restart one at a time, the primary last. A database with one replica is down while it restarts.`,
  "confirm.rolling": (name: string) => `${name} will replace its replicas.`,
  "confirm.env": (removed: string, added: string, changed: string, service: string) =>
    `${sentenceCase(
      new Intl.ListFormat("en").format(
        [
          removed && `remove ${removed}`,
          changed && `change ${changed}`,
          added && `add ${added}`,
        ].filter(Boolean),
      ),
    )} on ${service}.`,
  "confirm.data": (removed: string, added: string, changed: string, kind: string, name: string) =>
    `${sentenceCase(
      new Intl.ListFormat("en").format(
        [
          removed && `delete ${removed}`,
          changed && `change ${changed}`,
          added && `add ${added}`,
        ].filter(Boolean),
      ),
    )} in ${kindInSentence(kind)} ${name}.${removed ? " A deleted value can't be restored here." : ""}`,
  "confirm.keepsOld": (names: string, count: number) =>
    `${names} ${count === 1 ? "keeps" : "keep"} the old value until restarted.`,
  "confirm.readersKeepOld": (names: string, object: string, count: number) =>
    `${names} ${count === 1 ? "reads" : "read"} ${object} and ${count === 1 ? "keeps" : "keep"} the old value until restarted.`,
  "confirm.reloaderRestarts": (names: string, count: number) =>
    `Reloader then restarts ${names} with the new ${count === 1 ? "value" : "values"}.`,
  "confirm.configReloadOn": (name: string) =>
    `${name} restarts when a config file or secret it reads changes. Nothing restarts now.`,
  "confirm.securityRestricted": (name: string) =>
    `${name} becomes Strict: it runs as a non-root user and can't gain privileges. Its replicas are replaced.`,
  "confirm.securityBaseline": (name: string) =>
    `${name} becomes Compatible: it may run as root. Its replicas are replaced.`,
  "security.profile.restricted": "Strict",
  "security.profile.baseline": "Compatible",
  "security.about.restricted":
    "Runs as a non-root user and can't gain privileges. An image that runs as root, such as nginx:latest, won't start; use an unprivileged one, such as nginxinc/nginx-unprivileged.",
  "security.aboutBuilt":
    "Runs as a non-root user and can't gain privileges. Images built with Railpack run as user 1000. A Dockerfile needs a numeric user other than root, such as USER 1000.",
  "security.about.baseline":
    "May run as root, but still can't access the server or gain privileges.",
  "security.picked.restricted": (user: string) =>
    `Strict was selected because the image runs as user ${user}.`,
  "security.picked.baseline":
    "Compatible was selected because the image runs as root or specifies a user by name.",
  "security.projectRestricted":
    "This project allows only Strict services, so a Compatible one won't start. Ask an admin to set the project's Pod Security level to baseline.",
  "confirm.configReloadOff": (name: string) =>
    `${name} no longer restarts when its config files or secrets change.`,
  "confirm.alsoReads": (names: string, object: string, count: number) =>
    `Also affects ${names} (${count === 1 ? "it reads" : "they read"} ${object}).`,
  "confirm.alsoAffects": (names: string) => `Also affects ${names}.`,
  "confirm.addDomain": (host: string, service: string) => `Serve ${service} at ${host}.`,
  "confirm.port": (service: string, from: number, to: number) =>
    `${service} moves from port ${from} to ${to}: its container port, health checks, and PORT change, and its private addresses send traffic to ${to}.`,
  "confirm.image": (service: string, from: string, to: string) =>
    `The image of ${service} changes from ${from} to ${to}.`,
  "confirm.imageTo": (service: string, to: string) => `The image of ${service} changes to ${to}.`,
  "confirm.setBuild": (service: string) =>
    `Zeabur Builder builds ${service} from your repository, and each new build goes live.`,
  "confirm.setBuildUpload": (service: string) =>
    `Zeabur Builder builds ${service} from the folder you upload, and each new build goes live.`,
  "confirm.removeBuild": (service: string) =>
    `Zeabur Builder stops building ${service}, and its Build is deleted.`,
  "confirm.rebuild": (build: string) =>
    `Zeabur Builder builds ${build} again from its newest source.`,
  "confirm.rebuildNoCache": (build: string) =>
    `Zeabur Builder builds ${build} again from its newest source without the cache, so it takes longer.`,
  "confirm.buildOptions": (build: string) =>
    `Zeabur Builder builds ${build} with these options from the next build.`,
  "confirm.upload": (build: string) => `Zeabur Builder builds the folder you upload to ${build}.`,
  "confirm.autoUpdateOn": (service: string) =>
    `Each new build of ${service} will go live as soon as it finishes.`,
  "confirm.group": (service: string, group: string) =>
    `${service} moves to the ${group} group in the sidebar. Nothing restarts.`,
  "confirm.ungroup": (service: string) => `${service} leaves its group. Nothing restarts.`,
  "confirm.autoUpdateOff": (service: string) =>
    `${service} no longer updates on its own. You deploy each new version yourself.`,
  "confirm.imageUpdates": (service: string, policy: ImagePolicyKey, when?: string) =>
    `${service} will take ${imageTakeEn[policy]}, checked ${when ?? "every hour"}. Each update restarts it.`,
  "confirm.renameDomain": (from: string) => `Links to ${from} stop working.`,
  "confirm.removeDomain": (host: string, route: string) =>
    `Requests to ${host} no longer go through the route ${route}.`,
  "confirm.rollback": (revision: number) =>
    `Changes to the image, variables, resources, and other settings made after revision ${revision} are undone.`,
  "confirm.notRolledBack": "A rollback leaves config file and secret contents as they are.",
  "confirm.noShrink": "A disk can't shrink after it grows.",
  "confirm.addVolume": (size: string, service: string) => `${service} gets a new ${size} disk.`,
  "confirm.addVolumeIn": (size: string, service: string, container: string) =>
    `${service} gets a new ${size} disk mounted in its container ${container}.`,
  "confirm.moveMount": (service: string, from: string, to: string) =>
    `Move ${service}'s mount from ${from} to ${to}.`,
  "confirm.readOnly": (path: string, service: string) => `Make ${path} read-only in ${service}.`,
  "confirm.writable": (path: string, service: string) => `Make ${path} writable in ${service}.`,
  "confirm.mount": (service: string) => `Change a mount of ${service}.`,
  "confirm.removeVolume": (service: string, path: string) =>
    `${service} stops mounting ${path}. The disk and the data on it stay; to free the space, delete its disk under Objects.`,
  "confirm.swapClaim": (service: string, from: string, to: string) =>
    `${service} stops, then starts again with disk ${to} in place of ${from}. It is down for a short time.`,
  "confirm.probeSet.readiness": (
    service: string,
    check: string,
    period: number,
    _failures: number,
  ) =>
    `A replica of ${service} gets no traffic until ${check} succeeds (checked every ${period} s).`,
  "confirm.probeSet.liveness": (service: string, check: string, period: number, failures: number) =>
    `If ${check} fails ${failures} times in a row, the cluster restarts the container of ${service} (checked every ${period} s).`,
  "confirm.probeSet.startup": (service: string, check: string, period: number, failures: number) =>
    `The other checks of ${service} wait until ${check} succeeds; after ${failures} failures the cluster restarts the container (checked every ${period} s).`,
  "confirm.probeRemoved.readiness": (service: string) =>
    `Without its traffic check, a replica of ${service} gets traffic as soon as it starts.`,
  "confirm.probeRemoved.liveness": (service: string) =>
    `Without its restart check, a container of ${service} that hangs isn't restarted.`,
  "confirm.start.shell": (service: string) => `${service} starts with this shell command.`,
  "confirm.start.program": (service: string) => `${service} starts this program.`,
  "confirm.start.args": (service: string) =>
    `${service} runs its image's start program with these arguments.`,
  "confirm.start.own": (service: string) => `${service} runs its image's own command.`,
  "confirm.probeRemoved.startup": (service: string) =>
    `Without its startup check, the other checks of ${service} start as soon as the container does.`,
  "confirm.check.http": (port: string, path: string) => `GET ${path} on port ${port}`,
  "confirm.check.tcp": (port: string) => `connecting to port ${port}`,
  "confirm.check.grpc": (port: string) => `the gRPC health check on port ${port}`,
  "confirm.check.exec": (command: string) => `running ${command}`,
  "confirm.scale": (name: string, from: number, to: number) =>
    `Scale ${name} from ${from} to ${to} ${to === 1 ? "replica" : "replicas"}.`,
  "confirm.scaleTo": (name: string, to: number) =>
    `Scale ${name} to ${to} ${to === 1 ? "replica" : "replicas"}.`,
  "confirm.scaleZero": (name: string) =>
    `${name} stops: no replicas run until you scale it up again.`,
  "confirm.resources": (service: string, pairs: [string, string][]) =>
    `Resources of ${service}: ${pairs.map(([label, value]) => `${label} ${value}`).join(", ")}.`,
  "confirm.pullSecrets": (name: string, logins: string) =>
    `${name} pulls its images with ${logins}.`,
  "confirm.noPullSecrets": (name: string) =>
    `${name} pulls its images without an image registry login.`,
  "confirm.yamlAsIs": "The YAML is saved as written. Every field you changed takes effect at once.",
  "confirm.create": (kind: string, name: string) => `Create ${kindInSentence(kind)} ${name}.`,
  "confirm.scheduleTask": (name: string, service: string) =>
    `Add scheduled task ${name}. It runs the command in a new container copied from ${service}. ${service} doesn't restart.`,
  "confirm.runTask": (name: string) => `Run ${name} once now. Its schedule doesn't change.`,
  "confirm.editTask": (name: string) =>
    `Change when and how ${name} runs, from its next run. A run already going keeps going.`,
  "confirm.pauseTask": (name: string) =>
    `Stop running ${name} on schedule. A run already going keeps going, and Run now still works.`,
  "confirm.resumeTask": (name: string) => `Run ${name} on schedule again.`,
  "confirm.redirect": (host: string, to: string) => `Send visitors of ${host} to ${to}.`,
  "confirm.redirectOff": (host: string) => `Stop redirecting ${host}.`,
  "confirm.envImport": (kind: string, name: string, service: string) =>
    `${service} reads every key of ${kindInSentence(kind)} ${name} as variables. Its replicas restart.`,
  "confirm.publicPort": (port: string, name: string) =>
    `Open port ${port} of ${name} to the internet.`,
  "confirm.publicPortExternal": (port: string, name: string, external: number) =>
    `Open port ${port} of ${name} to the internet through external port ${external}.`,
  "confirm.publicPortOff": (port: string, name: string) =>
    `Stop opening port ${port} of ${name} to the internet. Clients outside the cluster can no longer connect through it.`,
  "confirm.envImportOff": (kind: string, name: string, service: string) =>
    `${service} stops reading the keys of ${kindInSentence(kind)} ${name}. Its replicas restart.`,
  "confirm.basicAuth": (route: string) =>
    `Ask for a password on every domain of Ingress ${route}. The cluster never stores the password itself, only a hash of it.`,
  "confirm.basicAuthOff": (route: string) => `Stop asking for a password on Ingress ${route}.`,
  "confirm.errorPageHtml": "Write the project's error pages to the page server's config file.",
  "confirm.pageServer": "Deploy the Error pages template as the page server, with these pages.",
  "confirm.template": (template: string) => `Deploy the ${template} template.`,
  "confirm.restoreTemplate": (name: string, n: string) =>
    `Restore settings for ${name} from v${n}.`,
  "action.restoreTemplate": "Restore settings",
  "confirm.upgradeTemplate": (template: string) =>
    `Upgrade the ${template} template to its latest version.`,
  "confirm.errorPages": (route: string) =>
    `Show the project's error pages on every domain of Ingress ${route}.`,
  "confirm.errorPagesOff": (route: string) => `Stop showing the error pages on Ingress ${route}.`,
  "confirm.ipAllow": (route: string, list: string) =>
    `Only ${list} can open the domains of Ingress ${route}. Any other address gets 403 Forbidden.`,
  "confirm.ipAllowOff": (route: string) => `Anyone can open the domains of Ingress ${route} again.`,
  "confirm.egressLimit": (name: string, list: string) =>
    `${name} can connect only to ${list}, this project, and DNS.`,
  "confirm.egressLimitNone": (name: string) => `${name} can connect only to this project and DNS.`,
  "confirm.egressLimitOff": (name: string) => `${name} can connect anywhere again.`,
  "confirm.maintenance": (host: string) =>
    `Show the maintenance page on ${host}. The service keeps running.`,
  "confirm.maintenanceOff": (host: string) => `Send visitors of ${host} to the service again.`,
  "confirm.copyS3Keys": (name: string, destination: string) =>
    `Create secret ${name} with keys copied from storage location ${destination}.`,
  "confirm.createBuiltServiceUpload": (name: string) =>
    `Create service ${name} and set up a build from the folder you uploaded.`,
  "confirm.createBuiltServiceGit": (name: string) =>
    `Create service ${name} and set up a build from your repository.`,
  "confirm.compose": (hosts: string[]) =>
    hosts.length > 0
      ? `Create the services in the Compose file. Anyone on the internet can open ${hosts.join(", ")}.`
      : "Create the services in the Compose file, reachable only from inside the cluster.",
  "confirm.createObjectStorage": (name: string, buckets: string[]) =>
    buckets.length > 0
      ? `Create object storage ${name} with ${plural(buckets.length, "bucket", "buckets")}: ${buckets.join(", ")}.`
      : `Create object storage ${name}.`,
  "confirm.createImageService": (name: string) => `Create service ${name} from its image.`,
  "confirm.createImageServicePublic": (name: string, host: string) =>
    `Create service ${name} from its image, open to anyone on the internet at ${host}.`,
  "confirm.createImageServiceInside": (name: string) =>
    `Create service ${name} from its image, reachable only from inside the cluster.`,
  "confirm.isolates": (name?: string) =>
    name
      ? `${name} then accepts and sends only what this and other policies allow; the cluster blocks the rest.`
      : "The cluster then blocks all traffic that no connection rule allows.",
  "confirm.isolatesProject":
    "Other projects can then no longer reach this project's services. Services in this project and Zeabur OSS components can still reach them.",
  "confirm.delete": (name: string) => `Delete ${name}. This can't be undone.`,
  "confirm.deleteDatabase": (name: string) =>
    `Delete ${name} and its data for good. Backups in object storage are kept.`,
  "action.restart": "Restart",
  "action.deploy": "Deploy",
  "action.upgrade": "Upgrade",
  "action.rebuild": "Build again",
  "action.upload": "Upload",
  "action.connectGit": "Connect",
  "action.stopBuilding": "Stop building",
  "action.saveBuildOptions": "Save build options",
  "action.autoUpdateOn": "Turn on",
  "action.autoUpdateOff": "Turn off",
  "action.saveVariables": "Save variables",
  "action.saveValues": "Save values",
  "action.turnOn": "Turn on",
  "action.turnOff": "Turn off",
  "action.makeStrict": "Make Strict",
  "action.makeCompatible": "Make Compatible",
  "action.addDomain": "Add domain",
  "action.renameDomain": "Change domain",
  "action.removeDomain": "Remove domain",
  "action.rollback": (revision: number) => `Roll back to revision ${revision}`,
  "action.grow": (size: string) => `Grow to ${size}`,
  "action.addVolume": "Add disk",
  "action.saveMount": "Save mount",
  "action.removeVariable": "Remove variable",
  "action.removeVolume": "Remove disk",
  "action.swapClaim": "Switch disk",
  "action.deleteVolume": "Delete disk",
  "action.saveVolumes": "Save disks",
  "action.saveStartCommand": "Save start command",
  "action.saveHealthChecks": "Save health checks",
  "action.scale": (replicas: number) => `Scale to ${replicas}`,
  "action.scaleMany": (n: number) =>
    `Change replica counts for ${n} ${n === 1 ? "service" : "services"}`,
  "action.restartMany": (n: number) => `Restart ${n} services`,
  "action.pause": "Pause",
  "action.resume": "Resume",
  "action.saveSchedule": "Save schedule",
  "action.pauseMany": (n: number) => `Pause ${n} services`,
  "action.saveResources": "Save resources",
  "action.save": "Save",
  "action.applyMany": (n: number) => `Apply ${n} changes`,
  "action.saveYaml": "Save YAML",
  "action.isolate": "Isolate",
  "action.allow": "Allow",
  "action.create": "Create",
  "action.redirect": "Redirect",
  "action.stopRedirect": "Remove redirect",
  "action.askPassword": "Ask for password",
  "action.openPort": "Open port",
  "action.closePort": "Close port",
  "action.stopPassword": "Remove password",
  "action.savePages": "Save pages",
  "action.startMaintenance": "Start maintenance",
  "action.endMaintenance": "End maintenance",
  "action.showErrorPages": "Show error pages",
  "action.hideErrorPages": "Turn off error pages",
  "action.limitAddresses": "Limit addresses",
  "action.removeLimit": "Remove limit",
  "action.delete": "Delete",
  // Toasts
  "toast.applied": "Applied",
  "toast.view": "View",
  "toast.undo": "Undo",
  "toast.undone": "Undone",
  "undo.scaleUp": (n: number) => `Scale ${plural(n, "service", "services")} back up`,
  "undo.scaleBack": (n: number) => `Scale ${n} services back`,
  "undo.many": (n: number) => `Undo ${n} changes`,
  "toast.managed": (tool: string) => `Managed by ${tool}`,
  "toast.managedHelm": "Change it in the chart's values and upgrade the release.",
  "toast.managedGit": (tool: string) => `Change it in the Git repository ${tool} syncs from.`,
  "title.env": (service: string) => `Variables for ${service}`,
  "title.data": (kind: string, name: string) => `${kind} ${name}`,
  "title.restartReplica": (replica: string) => `Restart replica ${replica}`,
  "title.rename": (name: string) => `Rename ${name}`,
  "title.restart": (service: string) => `Restart ${service}`,
  "title.measure": (service: string) => `Measure the use of ${service}`,
  "title.deployBuild": (service: string) => `Deploy the latest build to ${service}`,
  "title.rebuild": (build: string) => `Build ${build} again`,
  "title.gitSource": (service: string) => `Build ${service} from Git`,
  "title.uploadSource": (service: string) => `Build ${service} from a folder`,
  "title.stopBuilding": (build: string) => `Stop building ${build} from source`,
  "title.buildOptions": (build: string) => `Change how ${build} is built`,
  "title.addDomain": (host: string) => `Add ${host}`,
  "title.addPrivate": (name: string) => `Add a private address to ${name}`,
  "title.renameDomain": (from: string, to: string) => `${from} → ${to}`,
  "title.removeDomain": (host: string) => `Remove ${host}`,
  "title.uptimeOn": (host: string) => `Check whether ${host} answers`,
  "title.uptimeOff": (host: string) => `Stop checking ${host}`,
  "yaml.editSecret":
    "Values under data are base64-encoded, and stringData isn't accepted. To type plain text, edit the secret from a service's variables.",
  "title.editYaml": (name: string) => `Edit ${name}`,
  "title.delete": (kind: string, name: string) => `Delete ${kind} ${name}`,
  "yaml.delete": "Delete",
  "title.rollback": (service: string, revision: number) => `Roll back ${service} to #${revision}`,
  "releases.none": "Each time the image or a setting changes, a new deployment shows up here.",
  "deployments.title": "Deployments",
  "deployments.see": "See deployments",
  "deployments.unknown": "Change not recorded",
  "deployments.unknownBody":
    "The cluster no longer keeps the deployment before this one, so there is nothing to compare it with.",
  "deployments.andMore": (n: number) => `and ${n} more`,
  "deployments.firstUsed": "First used",
  "deployments.setting": "Setting",
  "deployments.this": "This version",
  "deployments.running": "In use",
  "deployments.notSet": "Not set",
  "deployments.same": "The settings are the same as in the version in use.",
  "deployments.yaml": "View YAML diff",
  "deployments.rollbackTo": "Roll back to this version",
  "deployments.rollback": "Roll back",
  "deployments.seeLogs": "View logs",
  "releases.noneTask": "Jobs and CronJobs don't keep deployment history.",
  "releases.current": "in use",
  "releases.compare": "Compare",
  "form.compute": "Compute",
  "form.health": "Health checks",
  "form.healthUnread": "Couldn't read the health checks.",
  "form.jobs": "Jobs run once. Change their template in YAML.",
  "form.replicas": "Replicas",
  "form.cpuRequest": "Reserved CPU",
  "form.notSet": "Not set",
  "form.cpuUnset": "Not set: nothing reserved. For example 0.25 cores.",
  "form.memoryUnset": "Not set: nothing reserved. For example 256 MiB.",
  "form.memoryRequest": "Reserved memory",
  "form.cpuLimit": "Maximum CPU",
  "form.memoryLimit": "Maximum memory",
  "form.suggestion": (cpu: string | undefined, memory: string | undefined) =>
    `Measured use suggests reserving ${[cpu, memory].filter(Boolean).join(" and ")}.`,
  "form.memoryMaximum": (max: string) => `Each container in this project can have at most ${max}.`,
  "form.useSuggestion": "Use suggestion",
  "form.measuring":
    "This service's usage is being measured. Suggested reserves appear here after the service runs for a while.",
  "form.notMeasured": "Suggested reserves are available after this service's usage is measured.",
  "form.startMeasuring": "Start measuring",
  "form.largestNode": (cores: string, memory: string) =>
    `Largest server: ${cores} ${Number(cores) === 1 ? "core" : "cores"}, ${memory}`,
  "form.outOfMemory":
    "The container last stopped because it ran out of memory. If its usage keeps reaching the maximum, raise the maximum.",
  "form.outOfMemoryAt": (ago: string) =>
    `The container last stopped because it ran out of memory (${ago}). If its usage keeps reaching the maximum, raise the maximum.`,
  "form.aboveRequestCpu": (used: string, request: string) =>
    `The busiest replica uses ${used}, more than the ${request} reserved. It may get less CPU when the server is busy.`,
  "form.aboveRequestMemory": (used: string, request: string) =>
    `The busiest replica uses ${used}, more than the ${request} reserved. When the server runs low on memory, it is among the first to be stopped.`,
  "form.badQuantity": "Enter an amount such as 0.25 cores or 512 MiB.",
  "form.badReplicas": "Enter a whole number from 0 to 1000.",
  "form.badNumber": "Enter a whole number above 0.",
  "form.probe.readiness": "Traffic check",
  "form.probe.liveness": "Restart check",
  "form.probe.startup": "Startup check",
  "form.probeEffect.readiness": "Traffic goes only to replicas that pass.",
  "form.probeEffect.liveness":
    "The cluster restarts a container if it repeatedly fails this check.",
  "form.probeEffect.startup": "Holds the other checks until the app has started.",
  "form.probeCheck": "Check",
  "form.probeNone": "None",
  "form.probeExec": "Command",
  "form.probePath": "Path",
  "form.probePort": "Port",
  "form.probeCommand": "Command",
  "form.probeCommand.missing": "Enter a command.",
  "form.probeCommand.unclosed": "A quotation mark is missing.",
  "form.probePeriod": "Every (s)",
  "form.probeFailures": "Failures",
  "form.probePreset": (port: string) => `HTTP on ${port}`,
  "form.requestAboveLimit": "The reserved amount can't be more than the maximum.",
  "form.computeBlocked": "Fix compute to save.",
  "form.readOnly": "Read-only",
  "form.statefulVolumes":
    "A StatefulSet's disks are set at creation. You can't add or remove them later.",
  "form.advanced": "Advanced",
  "form.claimName": "Disk name",
  "form.claimNameHint": "Creates a new disk. The name must not be in use already.",
  "form.accessMode": "Access mode",
  "form.accessModeHint": "Modes for several servers need storage that supports them.",
  "ops.managedEdit": (tool: string) => `Managed by ${tool}: change it at its source`,

  // Editing
  "edit.add": "Add",
  "edit.review": "Review changes",
  "edit.remove": (name: string) => `Remove ${name}`,
  "edit.cancel": "Cancel",
  "edit.undo": (name: string) => `Keep ${name}`,
  "vars.pasteHint": "Paste NAME=value lines into a name to add them all.",
  "vars.moveToSecret": "Move to a secret",
  "vars.moveBack": "Move back to the service",
  "vars.moveLead":
    "The service will read the value from the secret. This variable still takes priority over an imported one with the same name. Earlier versions of the service keep the old value. If it's a password, set a new password after the move.",
  "vars.moveSecret": "Secret",
  "vars.moveNew": "New secret",
  "vars.moveNewName": "Name of the new secret",
  "vars.moveKey": "Key",
  "vars.moveConfirm": "Move",
  "vars.moveHidden": "Show the value first.",
  "vars.moveExpands":
    "Kubernetes expands $(…) and $$ only in a plain variable, so this value can't move.",
  "vars.moveReading": "Reading the secret's keys…",
  "vars.moveUnread": "Couldn't read this secret's keys, so the variable can't move into it.",
  "vars.secretExists": "A secret with this name already exists. Choose it above.",
  "vars.keyTaken": "Another variable or change already uses this key. Choose another key.",
  "vars.badSecretName":
    "Use lowercase letters, digits, hyphens, and dots, and start and end with a letter or digit.",
  "vars.badKey": "Use letters, digits, hyphens, underscores, and dots.",
  "vars.overriddenByEnv": "Not used: a variable set on the service has this name.",
  "vars.overriddenBy": (source: string) => `Not used: ${source}, read later, has this name.`,
  "vars.dotenv": "Variables as .env",
  "vars.dotenvHint":
    "One NAME=value per line. Quotes, export and # comments work; a line left out is removed.",
  "vars.unread": (lines: number[]) =>
    `${lines.length === 1 ? "Line" : "Lines"} ${new Intl.ListFormat("en").format(lines.map(String))} ${lines.length === 1 ? "is" : "are"} not NAME=value.`,
  "vars.blocked": (n: number) => `Fix ${plural(n, "name", "names")} to save.`,
  "vars.state.added": "New",
  "vars.state.changed": "Changed",
  "vars.state.removed": "Pending removal",
  "vars.undo": "Undo",
  "vars.editConfig": "Edit config file",
  "vars.editSecret": "Edit secret",
  "vars.options": "More options",
  "vars.copyAll": "Copy all as .env",
  "vars.goTo": (service: string) => `Go to ${service}`,
  "vars.done": "Done",
  "vars.keyNamed": (key: string) => `Key ${key}`,
  "vars.editNamed": (name: string) => `Edit ${name}`,
  "vars.elsewhere": "From config files, secrets, and the system",
  "vars.dotenvMulti":
    "This service has several containers, so its variables are edited in the list.",
  "vars.moveNamed": (name: string) => `Move ${name} to a secret`,
  "vars.namePlaceholder": "NAME",
  "vars.valueOf": (name: string) => `Value of ${name}`,
  "vars.problem.empty": "Enter a name.",
  "vars.problem.invalid": "Use letters, digits, _, - and ., not starting with a digit.",
  "vars.problem.duplicate": "Another variable has this name.",
  "vars.problem.taken": "A config file, secret, or Kubernetes already sets this name.",
  "vars.editThere": "Change it where it is kept",
  "vars.inSecret": (secret: string, key: string) => `${key} in secret ${secret}`,
  "vars.fromDatabase": (database: string) => `From database ${database}`,
  "vars.allOfSecret": (secret: string) => `Every key in secret ${secret}`,
  "vars.inConfig": (file: string, key: string) => `${key} in config file ${file}`,
  "vars.allOfConfig": (file: string) => `Every key in config file ${file}`,
  "vars.fromFile": (path: string) => `The file ${path}`,
  "vars.field.podName": "The replica's name",
  "vars.field.namespace": "The project's Namespace",
  "vars.field.podIP": "The replica's IP address",
  "vars.field.hostIP": "The server's IP address",
  "vars.field.nodeName": "The server's name",
  "vars.field.serviceAccount": "The replica's service account",
  "vars.field.cpuLimit": "The CPU maximum",
  "vars.field.memoryLimit": "The memory maximum",
  "vars.field.cpuRequest": "The reserved CPU",
  "vars.field.memoryRequest": "The reserved memory",
  "vars.field.other": (path: string) => `The replica's ${path}`,
  "describe.view": "View",
  "describe.describe": "Description",
  "kind.Pod": "Replica",
  "kind.PersistentVolumeClaim": "Disk",
  "kind.Secret": "Secret",
  "kind.ConfigMap": "Config file",
  "vars.add": "Add variable",
  "vars.name": "Name",
  "vars.value": "Value",
  "vars.container": "Container",
  "data.addKey": "Add key",
  "data.key": "Key",
  "data.readers": "Read by",
  "reload.switch": "Restart when its config files or secrets change",
  "reload.hint": "Restart the service yourself for it to read the new files and secrets.",
  "reload.on": "The service restarts, whoever makes the change.",
  "reload.notInstalled":
    "Reloader isn't installed in this cluster, so nothing restarts yet. Ask a cluster administrator to install Stakater Reloader.",
  "reload.stopped":
    "Reloader is installed but isn't running. Changes won't restart the service until Reloader runs again.",
  "reload.how": "How it works",
  "reload.mechanism":
    "Stakater Reloader, running in the cluster, restarts it. This setting is the annotation reloader.stakater.com/auto on the workload; it restarts nothing by itself.",
  "reload.named": (names: string) =>
    `The service's annotations also list ${names}. Changes to those items restart the service even when this setting is off.`,
  "reload.unknown":
    "You don't have permission to check whether Reloader is running in this cluster.",
  "reload.running": "Reloader runs in this cluster.",
  "data.show": (key: string) => `Show the value of ${key}`,
  "data.hide": (key: string) => `Hide the value of ${key}`,
  "data.bytes": (n: number) => (n === 1 ? "1 byte" : `${n} bytes`),
  "data.download": (key: string) => `Download ${key}`,
  "data.unavailable": "Couldn’t read the contents or their version. Reopen them to try again.",
  "data.binary": "Binary",
  "data.noChanges": "No changes.",
  "net.addDomain": "Add domain",
  "net.addDomainLater": "The domain takes effect after you apply the changes.",
  "net.addDomainBody": "Use this domain, or replace it with your own.",
  "net.wholeDomain": "Enter a full domain, such as app.example.com.",
  "net.menu.copy": "Copy domain",
  "net.domain": "Domain",
  "net.routeKind": "Route",
  "net.viaIngress": "Ingress (default)",
  "net.viaGateway": (gateway: string, listener: string) =>
    `Gateway ${gateway}, listener ${listener}`,
  "net.gatewayMismatch":
    "This Gateway doesn't serve this domain. Choose another Gateway or Ingress.",
  "net.gatewayHttps": "HTTPS comes from the Gateway's listener.",
  "diagnosis.evidence": "Evidence",
  "diagnosis.replica": "Replica",
  "diagnosis.exitCode": "Exit code",
  "diagnosis.action.logs": "View logs",
  "diagnosis.action.memory": "Change memory",
  "diagnosis.action.healthChecks": "Change health checks",
  "diagnosis.action.networking": "View domains",
  "diagnosis.action.networkingTab": "View networking",
  "diagnosis.action.events": "View events",
  "diagnosis.action.replicas": "Change replicas",
  "diagnosis.action.reservation": "Change reservation",
  "diagnosis.action.variables": "View variables",
  "diagnosis.action.storage": "View disks",
  "diagnosis.action.yaml": "Edit YAML",
  "diagnosis.action.security": "Change security settings",
  "gap.who": (names: string[], noun: "service" | "project" | "object") =>
    names.length > 2
      ? plural(names.length, noun, `${noun}s`)
      : new Intl.ListFormat("en").format(names),
  "gap.names": (names: string, why: string) => `${names}. ${why}`,
  "gap.allowBuilds": "Allow builds",
  "gap.limitConnections": "Limit connections",
  "gap.turnOn": "Turn on",
  "gap.look": "View",
  "gap.editYaml": "Edit YAML",
  "gap.actionsFor": (title: string) => `More actions for “${title}”`,
  "gap.skip": "Skip",
  "gap.restore": "Restore",
  "gap.skipTitle": (title: string) => `Skip “${title}”`,
  "gap.restoreTitle": (title: string) => `Restore “${title}”`,
  "suggestions.title": "Suggestions",
  "suggestions.skipped": "Skipped",
  "suggestions.none": "Nothing is missing",
  "suggestions.noneBody": "New suggestions show on the project's Overview.",
  "suggestions.about": (name: string) => `Only for ${name}`,
  "suggestions.all": "Show the whole project",
  "gap.title.blocked-connection": (who: string, _n: number) => `The connection ${who} is blocked`,
  "gap.why.blocked-connection": "A connection rule doesn't allow it, so requests fail",
  "gap.title.claim-lost": (who: string, n: number) =>
    `${who} lost ${n === 1 ? "its" : "their"} disk`,
  "gap.why.claim-lost": "Check the backups before you replace it",
  "gap.title.dangling-route": (who: string, _n: number) =>
    `Requests to ${who} don't reach a service`,
  "gap.why.dangling-route":
    "The route names a service, port, or Gateway that doesn't exist, or no Gateway has accepted it",
  "gap.title.database-without-backup": (who: string, n: number) =>
    `${who} ${n === 1 ? "has" : "have"} no backups`,
  "gap.why.database-without-backup":
    "If the disk fails or data is deleted by mistake, it can't be restored",
  "gap.title.degraded-volume": (who: string, _n: number) => `The disk of ${who} is missing copies`,
  "gap.why.degraded-volume": "If another server fails, the data can be lost",
  "gap.title.dns-egress": (who: string, _n: number) => `${who} may not be able to look up names`,
  "gap.why.dns-egress": "A connection rule blocks the cluster's DNS",
  "gap.title.ephemeral-data": (who: string, n: number) =>
    `${who} ${n === 1 ? "doesn't" : "don't"} keep data on a disk`,
  "gap.why.ephemeral-data": "The data is lost every time a replica is replaced",
  "gap.title.faulted-volume": (who: string, _n: number) => `The disk of ${who} can't be used`,
  "gap.why.faulted-volume": "No copy of its data is available, so the service can't mount it",
  "gap.title.hpa-metric": (who: string, _n: number) => `${who} stopped scaling automatically`,
  "gap.why.hpa-metric": "The metric it scales by can't be read",
  "gap.title.network-policy-not-enforced": (_who: string, _n: number) =>
    "This project's connection rules have no effect",
  "gap.why.network-policy-not-enforced":
    "The cluster's network plugin doesn't support them. Ask a cluster administrator",
  "gap.title.no-network-policy": (who: string, n: number) =>
    `${who} ${n === 1 ? "has" : "have"} no rule that limits incoming connections`,
  "gap.title.paused-rollout": (who: string, _n: number) => `The update of ${who} is paused`,
  "gap.why.paused-rollout": "Some replicas still run the old version",
  "gap.title.pod-security-warn": (_who: string, _n: number) =>
    "Services aren't checked for excess permissions",
  "gap.why.pod-security-warn":
    "Once it's on, the check lists the services that run as root or with other risky permissions",
  "gap.title.project-without-network-policy": (who: string, _n: number) =>
    `The settings of ${who} don't limit connections from other projects`,
  "gap.title.retired-ingress-controller": (who: string, _n: number) =>
    `The controller of ${who} is no longer maintained`,
  "gap.why.retired-ingress-controller": "It gets no more security fixes",
  "gap.title.service-selector": (who: string, _n: number) =>
    `The private address ${who} leads nowhere`,
  "gap.why.service-selector": "Its labels match no replica",
  "gap.title.store-open": (who: string, n: number) =>
    `${who} ${n === 1 ? "has" : "have"} no rule that limits incoming connections`,
  "gap.why.store-open": "The metrics or logs of every project are stored there",
  "gap.title.store-policy": (who: string, _n: number) =>
    `The connection rule of ${who} differs from the default`,
  "gap.why.store-policy":
    "The store holds metrics or logs for all projects. Network rules control who can reach it.",
  "gap.title.volume-without-backup": (who: string, n: number) =>
    `${who} ${n === 1 ? "has" : "have"} no backups`,
  "gap.why.volume-without-backup":
    "If the disk fails or data is deleted by mistake, it can't be restored",
  "gap.nodeWarnings": (n: number) => `View ${plural(n, "warning", "warnings")}`,
  "gap.why.longhorn-copies":
    "If the server with the copy goes down, services that use the volume stop. A new value applies only to volumes created later.",
  "gap.why.traefik-replicas":
    "If its server goes down, websites can't be reached until Traefik starts on another one.",
  "gap.twoCopies":
    "If both servers with a copy go down, services that use the volume stop. A new value applies only to volumes created later.",
  "gap.reviewSetting": "Review setting",
  "gap.install": "Install",
  "gap.setUpBackups": "Set up backups",
  "gap.openSettings": "Open settings",
  "fix.warnRestricted": (project: string) => `Add the warn label to ${project}`,
  "gap.unreadable": "You don't have permission to run some checks.",
  "reach.title": "Connection rules",
  "reach.addPolicy": "Add rule",
  "reach.isolate": "Isolate this service",
  "reach.allowIngress": "Allow traffic from public domains",
  "reach.planIsolate": (name: string) => `Isolate ${name}`,
  "reach.planAllowIngress": (name: string) => `Let public domains reach ${name}`,
  "reach.planAllowFrom": (from: string, to: string) => `Let ${from} reach ${to}`,
  "reach.policies": "Rules",
  "reach.in": "Allow in",
  "reach.out": "Allow out",
  "reach.otherProjects": "Other projects",
  "reach.dns": "DNS lookups",
  "reach.outside": "Outside the cluster",
  "reach.cni": "Whether these rules are enforced depends on the cluster's network plugin (CNI).",
  "reach.allowed": "Allowed projects",
  "reach.noneTicked": "With nothing ticked, no other project can connect",
  "reach.noOthers": "There are no other projects yet. Services in this project can still connect.",
  "reach.others": (n: number, s: string) =>
    `${n === 1 ? "Another network rule stays" : `${n} other network rules stay`} as written: ${s}. ${n === 1 ? "It" : "They"} can still decide who reaches a service.`,
  "reach.noRestart": "Nothing restarts",
  "reach.noLabels": (name: string) =>
    `Can't add a rule: the Pods of ${name} have no labels, and rules find Pods by label. Add one in the YAML first.`,
  "projectSettings.gib": "GiB",
  "projectSettings.cores": "cores",
  "reach.limited": "Partly",
  "reach.blocked": "Blocked",
  "reach.edgeBlocked": "Blocked by a connection rule",
  "reach.edgeLimited": "Only partly allowed by connection rules",
  "reach.allowFromPick": "Allow from a service…",
  "reach.limitOut": "Limit where this service can connect",
  "reach.rulesApply": (n: number) => plural(n, "rule applies", "rules apply"),
  "reach.rules": (n: number) => plural(n, "rule", "rules"),
  "reach.lead": (clauses: string[], capital: boolean) => {
    const text = clauses.join("; ")
    return `${capital ? text.charAt(0).toUpperCase() + text.slice(1) : text}.`
  },
  "reach.lead.none": (name: string) => `${name} accepts no other service`,
  "reach.lead.all": (name: string) => `${name} accepts every service in the project`,
  "reach.lead.only": (name: string, n: number) =>
    `${name} accepts only ${plural(n, "service", "services")}`,
  "reach.services": (n: number) => plural(n, "service", "services"),
  "reach.lead.otherProjects": "other projects",
  "reach.lead.domains": "public domains",
  "reach.lead.blocked": (list: string, one: boolean) => `${list} ${one ? "is" : "are"} blocked`,
  "reach.lead.limited": (list: string, one: boolean) =>
    `${list} ${one ? "is" : "are"} partly allowed`,
  "reach.lead.allowed": (list: string, one: boolean) => `${list} ${one ? "is" : "are"} allowed`,
  "reach.more": (n: number) => `+${n} more`,
  "reach.filter": "Filter services",
  "reach.service": "Service",
  "reach.via": "Rule",
  "reach.allow": "Allow",
  "reach.noMatch": "No services match.",
  "vuln.label": "Known vulnerabilities",
  "vuln.unscanned": (containers: string) => `Not scanned: ${containers}`,
  "vuln.severity.critical": "Critical",
  "vuln.severity.high": "High",
  "vuln.severity.medium": "Medium",
  "vuln.severity.low": "Low",
  "vuln.severity.unknown": "Not rated",
  "vuln.scanned": "Last scan: ",
  "vuln.fixed": (now: string, fixed: string) => `Version ${now}, fixed in ${fixed}`,
  "vuln.unfixed": (now: string) => `Version ${now}, no fix yet`,
  "vuln.container": (name: string) => `Container: ${name}`,
  "vuln.secrets": "Secrets in the image",
  "vuln.secretCount": (n: number) =>
    n === 1 ? "1 secret in the image" : `${n} secrets in the image`,
  "findings.line": (parts: string[]) => new Intl.ListFormat("en").format(parts),
  "findings.title": "Security",
  "findings.behaviors": (n: number) => plural(n, "suspicious action", "suspicious actions"),
  "findings.vulnerabilities.critical": (n: number) =>
    plural(n, "critical vulnerability", "critical vulnerabilities"),
  "findings.vulnerabilities.high": (n: number) =>
    plural(n, "high-severity vulnerability", "high-severity vulnerabilities"),
  "findings.vulnerabilities.medium": (n: number) =>
    plural(n, "medium-severity vulnerability", "medium-severity vulnerabilities"),
  "findings.vulnerabilities.low": (n: number) =>
    plural(n, "low-severity vulnerability", "low-severity vulnerabilities"),
  "findings.vulnerabilities.unknown": (n: number) =>
    plural(n, "unrated vulnerability", "unrated vulnerabilities"),
  "findings.happened": (ago: string, n: number) => `${ago}, ${n === 1 ? "once" : `${n} times`}.`,
  "findings.others": (n: number) =>
    `${plural(n, "other suspicious action", "other suspicious actions")}.`,
  "findings.canFix": (list: string) => `${list} with a fix`,
  "findings.notFixable": (n: number) => `${n} more ${n === 1 ? "has" : "have"} no fix yet.`,
  "findings.first.behavior": "Suspicious actions found",
  "findings.first.behavior.next": "Check whether you or a teammate did this.",
  "findings.first.secrets": "The image contains secrets",
  "findings.first.secrets.next":
    "Replace them where they are used, then build an image without them.",
  "findings.first.fix": "Some vulnerabilities have a fix",
  "findings.first.fix.next": "Use an image with the fixed versions.",
  "findings.first.noFix": "No fix yet",
  "findings.first.noFix.next":
    "The images have known vulnerabilities, but no fixed version is out.",
  "findings.none": "Nothing found",
  "findings.waiting": "Not scanned yet",
  "findings.someWaiting": "Some images not scanned",
  "findings.waiting.why": "The images are scanned within a few minutes.",
  "findings.absent": "No checks for services are installed",
  "findings.unread": "Couldn't check everything",
  "findings.install": "See what to install",
  "findings.notInstalled": "Checks aren't installed",
  "findings.images": "Images",
  "findings.behavior": "Behavior",
  "findings.suspicious": "Suspicious actions",
  "findings.suspect": (name: string) => `${name} did something suspicious`,
  "findings.times": (n: number) => `, ${n} times`,
  "findings.full":
    "The Falco report is full. New alerts replace the oldest ones. Copy any alerts you need to keep now.",
  "findings.command": "Command",
  "findings.lastTime": "Last time",
  "findings.replica": "Replica",
  "findings.container": "Container",
  "findings.user": "User",
  "findings.rule": "Falco rule",
  "findings.secretsRead": "Anyone who can download this image can read them.",
  "findings.fixable": (n: number) => `Fixable ${n}`,
  "findings.all": (n: number) => `All ${n}`,
  "findings.scanned": (n: number) => `Scanned the images of ${plural(n, "service", "services")}: `,
  "findings.stopped.falco": "New suspicious actions may go unnoticed",
  "findings.stopped.falco.why": "Falco isn't running.",
  "findings.stopped.trivy-operator": "New images aren't scanned",
  "findings.stopped.trivy-operator.why": "Trivy Operator isn't running.",
  "findings.ownServices":
    "The Security page of a service in your projects still shows what was found there.",
  "findings.inTab": "What it found is on the cluster's Security page",
  "alerts.did.terminal": "Opened a terminal in the container",
  "alerts.did.shell": "Started a shell from a program that normally doesn't",
  "alerts.did.passwords": "Read a system password file",
  "alerts.did.traversal": "Read a system file through a manipulated path",
  "alerts.did.systemUser": "Ran a command as a system account",
  "alerts.did.api": "Contacted the Kubernetes API",
  "alerts.did.netcat": "Used netcat to let others run commands",
  "alerts.did.searchKeys": "Searched for private keys or passwords",
  "alerts.did.awsKeys": "Searched for AWS keys",
  "alerts.did.clearLogs": "Cleared logs",
  "alerts.did.wipe": "Erased large amounts of data from a disk",
  "alerts.did.link": "Created a link to a system file",
  "alerts.did.packets": "Opened a raw network socket",
  "alerts.did.remoteShell": "Sent a program's input and output over the network",
  "alerts.did.kernel": "Tried to load a kernel module",
  "alerts.did.escape": "Tried to break out of the container",
  "alerts.did.attach": "Attached to another running program",
  "alerts.did.antiDebug": "Tried to avoid being inspected",
  "alerts.did.memory": "Ran a program from memory",
  "alerts.did.newProgram": "Ran a program that isn't in the image",
  "alerts.did.ssh": "Connected over SSH on an unusual port",
  "alerts.nodes": "Server alerts",
  "alerts.severity.critical": "Critical",
  "alerts.severity.high": "High",
  "alerts.severity.medium": "Medium",
  "alerts.severity.low": "Low",
  "alerts.severity.info": "Info",
  "alerts.output": "Falco's message",
  "alerts.recentNodes": "Up to 100 recent server alerts; when full, Falco drops the oldest first.",
  "dataBackups.list": "Databases and disks",
  "dataBackups.restorableTo": "Can be restored to",
  "dataBackups.none": "No backup",
  "dataBackups.waiting": "No backup has finished yet",
  "dataBackups.unknown": "Restore time unavailable",
  "dataBackups.unsupported": "Can't back up this database",
  "dataBackups.failing": "New backups are failing",
  "dataBackups.noRestorable": "No backup to restore",
  "dataBackups.stopped": "Automatic backups are stopped",
  "dataBackups.noSeparate": "No separate disk backup",
  "dataBackups.inProject": "Files included in the project backup",
  "dataBackups.disk": "Disk",
  "dataBackups.filter": "Filter databases and disks",
  "dataBackups.noMatch": "No databases or disks match",
  "dataBackups.outage": (place: string) => `Backups to ${place} are failing`,
  "dataBackups.since": (time: string) => `Nothing new has been saved since ${time}.`,
  "dataBackups.affects": (names: string) => `Affects ${names}.`,
  "dataBackups.check": "Check settings",
  "dataBackups.notInstalled": "Backups need a component that isn't installed",
  "dataBackups.whole": "The whole project",
  "dataBackups.wholeUnknown":
    "Project backup status unavailable. Open cluster backups for details.",
  "dataBackups.notBackedUp": "The whole project isn't backed up",
  "dataBackups.wholeNone": "If the project is deleted by mistake, it can't be restored.",
  "dataBackups.canRestoreTo": (time: string) => `Can be restored to ${time}`,
  "dataBackups.canRestoreToWith": (time: string, holds: string) =>
    `Can be restored to ${time}. ${holds}`,
  "dataBackups.wholeFailed": "The last project backup failed",
  "dataBackups.holds": "Includes services, settings, and domains.",
  "dataBackups.holdsDisks": "Includes services, settings, domains, and files on disks.",
  "dataBackups.holdsBut": (names: string) =>
    `Includes services, settings, and domains, but not the files on ${names}.`,
  "dataBackups.databasesApart": "Restore databases on their own rows.",
  "dataBackups.restoreProject": "Restore project",
  "dataBackups.askAdmin": "To restore the project, ask a cluster administrator.",
  "dataBackups.none.data": "This project has no databases or disks",
  "dataBackups.none.why": "Backups cover the data in databases and disks.",
  "volumeRestore.noSnapshot": "No stored backup of this disk was found.",
  "backups.title": "Backups",
  "backups.namespace": "All objects in the project",
  "backups.unscheduled": "No schedule",
  "backups.none": "Not backed up",
  "backups.unreadable": (names: string) => `Couldn't read ${names}. Open the object for details.`,
  "backups.noRun": "No backup yet",
  "backups.seeComponents": "Open components",
  "backups.refused": (module: string) =>
    `Ask a cluster admin for permission to read ${module} backups.`,
  "backups.settings": "Backup settings",
  "backups.settings.object": "Schedule",
  "backups.settings.provider": "Backup tool",
  "backups.settings.keys": "Storage keys",
  "backups.volume.inProject": (names: string) =>
    `The project backup includes the files on ${names}.`,
  "backups.paused": "Paused",
  "backups.succeeded": "Succeeded",
  "backups.partiallyFailed": "Partly failed",
  "backups.failed": "Failed",
  "backups.running": "Running",
  "backups.unknown": "Status unavailable",
  "backups.veleroVolumesNeedSnapshots": "disk data only with snapshots",
  "backups.volume.set": "Back up this disk",
  "backups.volume.body":
    "This disk's files are copied to S3-compatible storage on a schedule. The keys and the repository password stay in a secret in this project, and backups keep running without Zeabur OSS.",
  "backups.volume.folderHint": (folder: string) => `${folder} when left empty.`,
  "backups.volume.keepLast": "Keep the newest",
  "backups.volume.keepDaily": "Keep daily, in days",
  "backups.volume.keepWeekly": "Keep weekly, in weeks",
  "backups.volume.problem.keep": "Whole numbers: 1 to 365 days, up to 100 newest, up to 520 weeks.",
  "backups.volume.password": (secret: string) =>
    `A repository password is generated and stored in the secret ${secret}. Without the password, you can't read the backups. Keep a copy somewhere else.`,
  "backups.volume.root":
    "The service runs as root, so its backups do too and can read every file of the disk.",
  "backups.volume.user": (user: number) =>
    `Backups run as user ${user}, as the service does, so they meet Strict security.`,
  "backups.volume.imageUser":
    "The service sets no user, so backups run as a non-root user and meet Strict security. They skip files that only the service's user may read: set a user in the service's security settings to include them.",
  "backups.volume.restricted":
    "This project allows only Strict services and refuses replicas that run as root, but backups of this service run as root. Set the service to Strict, or ask a cluster administrator to let the project allow Compatible services.",
  "backups.volume.openSecurity": "Open security settings",
  "backups.volume.stop": "Stop backups",
  "backups.volume.planStop": (claim: string) => `Stop backups of ${claim}`,
  "backups.volume.stopSaid": (claim: string) =>
    `${claim} is no longer backed up. The backups taken stay in the bucket, and the secret with the restore password is kept too.`,
  "backups.volume.long": "This disk can't be backed up: its name is longer than 63 characters.",
  "backups.volume.notInstalled": "Ask a cluster admin to install K8up for disk backups.",
  "backups.volume.openK8up": "Open the component",
  "backups.volume.planNow": (claim: string) => `Back up ${claim} now`,
  "backups.volume.keeps": (list: string) => `keeps ${list}`,
  "backups.volume.keep.last": (n: number) => `the newest ${n}`,
  "backups.volume.keep.hourly": (n: number) => `${n} hourly`,
  "backups.volume.keep.daily": (n: number) => `${n} daily`,
  "backups.volume.keep.weekly": (n: number) => `${n} weekly`,
  "backups.volume.keep.monthly": (n: number) => `${n} monthly`,
  "backups.volume.keep.yearly": (n: number) => `${n} yearly`,

  "backups.volume.liveFiles":
    "Files a running database is writing may be copied in an unfinished state. Back a database up with its own backups, or back up its dump instead with",
  "volumeRestore.swapTitle": (service: string, into: string) => `Switch ${service} to ${into}`,
  "volumeRestore.swapDowntime": (service: string) =>
    `${service} stops, then starts again, so it is down for a short time.`,
  "volumeRestore.keep": (claim: string) =>
    `The original disk ${claim} is kept. Delete it when you no longer need it.`,
  "volumeRestore.startTitle": (service: string) => `Start ${service}`,
  "volumeRestore.inPlaceTitle": (claim: string) => `Restore ${claim} in place`,
  "volumeRestore.newTitle": (claim: string) => `New disk from a backup point of ${claim}`,
  "volumeRestore.asUser": "The restore runs as the same user as the backups.",
  "volumeRestore.warnRepo":
    "Anyone who can restore can read every backup in this project's backup repository.",
  "volumeRestore.name": "New disk name",
  "volumeRestore.sameAs": (size: string, storageClass: string) =>
    `Same size and storage class as the original: ${size}, ${storageClass}.`,
  "volumeRestore.badName":
    "Use 1 to 63 lowercase letters, digits, or hyphens. Start and end with a letter or digit, and don't reuse the original disk's name.",
  // Cluster → Backups (Velero)
  "cluster.backups": "Backups",
  "clusterBackups.what": "the cluster's backups",
  "clusterBackups.verdict.noLocation": "Backups aren't set up. Choose where they go first.",
  "clusterBackups.verdict.locationUnavailable":
    "Velero can't reach the backup location, so backups fail.",
  "clusterBackups.verdict.noSchedule":
    "A backup location is set, but no schedule runs backups yet.",
  "clusterBackups.verdict.paused": "Backups are paused.",
  "clusterBackups.verdict.scheduleRefused": "The backup schedule isn't valid, so no backups run.",
  "clusterBackups.verdict.missed": "Scheduled backups have stopped.",
  "clusterBackups.verdict.waiting": "Backups are set up. None has run yet.",
  "clusterBackups.verdict.failed": "The last backup didn't finish.",
  "clusterBackups.verdict.running": "A backup is running.",
  "clusterBackups.verdict.ok": "Backups run on schedule.",
  "clusterBackups.verdict.unknown":
    "Backup status unavailable. Open cluster backups to see the run history.",
  "clusterBackups.sizeUnknown": "Some disk backup sizes are missing, so there's no total.",
  "clusterBackups.unreadable": (names: string) =>
    `Couldn't read ${names}. Open the records below for details.`,
  "clusterBackups.lastGood": "Last complete backup",
  "clusterBackups.coverage.title": "Backups by kind of data",
  "clusterBackups.coverage.data": "Data",
  "clusterBackups.coverage.method": "Backed up by",
  "clusterBackups.coverage.status": "Status",
  "clusterBackups.coverage.databases": "PostgreSQL, MongoDB",
  "clusterBackups.coverage.databasesMethod":
    "Database backups to S3. No K8up or Velero needed. Set up in each database's Backups tab.",
  "clusterBackups.coverage.perDatabase": "Shown on each database",
  "clusterBackups.coverage.volumes": "Disks",
  "clusterBackups.coverage.volumesMethod": "K8up, to S3. Turn on in the service's settings.",
  "clusterBackups.coverage.project": "Whole project",
  "clusterBackups.coverage.projectMethod": "Velero, to S3. Set up on this page.",
  "clusterBackups.coverage.installed": (name: string) => `${name} installed`,
  "clusterBackups.coverage.install": (name: string) => `Install ${name}`,
  "clusterBackups.coverage.unfinished": (name: string) => `${name}: installation incomplete`,
  "clusterBackups.location": "Where backups go",
  "clusterBackups.edit": "Edit",
  "clusterBackups.cancel": "Cancel",
  "clusterBackups.bucket": "Bucket",
  "clusterBackups.endpoint": "Endpoint",
  "clusterBackups.endpointHint": "Leave empty for AWS S3. For R2, B2, or MinIO, their S3 address.",
  "clusterBackups.awsS3": "AWS S3",
  "clusterBackups.folder": "Folder",
  "clusterBackups.folderHint": "Optional. Keeps these backups apart from other files.",
  "clusterBackups.region": "Region",
  "clusterBackups.regionHint": "us-east-1 when left empty.",
  "clusterBackups.accessKey": "Access key ID",
  "clusterBackups.secretKey": "Secret access key",
  "s3d.caCert": "CA certificate",
  "s3d.caCertHint":
    "Only for a store whose certificate your own CA signs, such as a self-hosted MinIO. Paste the CA in PEM.",
  "s3d.ownCa": "Own CA",
  "clusterBackups.keepCa": "Leave empty to keep the CA the location trusts.",
  "clusterBackups.keepKeys": "Leave both empty to keep the keys it has.",
  "clusterBackups.status": "Status",
  "clusterBackups.phase.available": "Reachable",
  "clusterBackups.phase.unavailable": "Can't reach",
  "clusterBackups.phase.unknown": "Not checked yet",
  "clusterBackups.phase.lastFailed": "Last backup failed",
  "clusterBackups.phase.noBackup": "Reachable, no backup yet",
  "clusterBackups.phase.backupUnknown": "Connected. See backup history for the last run.",
  "clusterBackups.locationProblem.accessDenied":
    "The storage refused the keys. Check the access key and what it may do.",
  "clusterBackups.locationProblem.notFound": "The bucket doesn't exist. Check its name.",
  "clusterBackups.locationProblem.unreachable":
    "Velero can't reach the storage. Check the endpoint and the network.",
  "clusterBackups.locationProblem.other": "Velero couldn't use the storage. Its logs say why.",
  "clusterBackups.goesTo": "Goes to",
  "clusterBackups.lastRun": "Last run",
  "clusterBackups.noneYet": "None yet",
  "clusterBackups.noDefault": "No default location, so its backups fail",
  "clusterBackups.locationUnread": "Storage location unavailable",
  "clusterBackups.scheduleUnread": "Couldn't read the backup schedule",
  "clusterBackups.historyUnread": "Couldn't read the backup history",
  "clusterBackups.locationGone": "Velero has no location by this name",
  "clusterBackups.checked": "checked",
  "clusterBackups.inside":
    "This endpoint looks like storage inside this cluster. If the cluster is lost, its backups go with it.",
  "clusterBackups.problem.bucket": "3 to 63 lowercase letters, digits, dots, and hyphens.",
  "clusterBackups.problem.endpoint": "An http:// or https:// address.",
  "clusterBackups.problem.prefix": 'No spaces or "..".',
  "clusterBackups.problem.keys": "Both keys are needed.",
  "clusterBackups.problem.bothKeys": "Enter both keys, or neither to keep the ones it has.",
  "clusterBackups.problem.keep": "From 1 to 365 days.",
  "clusterBackups.problem.projects": "Choose at least one project.",
  "clusterBackups.schedule": "Schedule",
  "clusterBackups.runs": "Runs",
  "clusterBackups.keeps": "Keeps",
  "clusterBackups.keepDays": (days: number) => plural(days, "day", "days"),
  "clusterBackups.except": (scope: string, names: string) => `${scope} except ${names}`,
  "clusterBackups.done.incomplete": (name: string) => `Only part of ${name} was restored`,
  "restore.volume.listDenied": (resource: string) =>
    `Ask a project admin for permission to list ${resource} to find the restore log.`,
  "restore.volume.noStatus":
    "K8up hasn't reported a result. Open the restore in Objects to see its status.",
  "restore.volume.logLimit":
    "Only recent logs are shown. Open this restore's Job in Objects to read its log.",
  "restore.volume.logUnread": "Couldn't read the restore log. Reload the page to try again.",
  "restore.volume.logIncomplete":
    "The log has no result from restic. Restore again to see the result.",
  "restore.volume.logGone": "The restore log is gone. Restore again to see the result.",
  "restore.volume.logDenied": "Ask a project admin for permission to read replica logs.",
  "restore.volume.retry": "Try restore again",
  "restore.volume.stopped": (service: string) => `${service} is still stopped`,
  "restore.volume.switch": (service: string) =>
    `${service} still uses the original disk. You can switch back later`,
  "restore.volume.unknown": (name: string) => `No restore result for ${name}`,
  "clusterBackups.covers": "Covers",
  "clusterBackups.wholeCluster": "Whole cluster",
  "clusterBackups.wholeClusterHint": "Every project and namespace, including ones added later.",
  "clusterBackups.chosenProjects": "Chosen projects",
  "clusterBackups.chosenProjectsHint": "Only the projects you select.",
  "clusterBackups.volumes": "Disks",
  "clusterBackups.fsOn": "File backup is on for mounted disks",
  "clusterBackups.fsOff": "File backup isn't on for every disk",
  "clusterBackups.time": "Time",
  "clusterBackups.pickTime": "Choose a time",
  "clusterBackups.asSet": (words: string) => `As set: ${words}`,
  "clusterBackups.keepCustom": "Leave empty to keep the current retention.",
  "clusterBackups.keep": "Keep, in days",
  "clusterBackups.pause": "Pause",
  "clusterBackups.resume": "Resume",
  "clusterBackups.noSchedule": "No schedule yet. A daily backup kept for 7 days is a good start.",
  "clusterBackups.needLocation": "Set where backups go first.",
  "clusterBackups.other": (name: string) => `${name}, set up outside Zeabur OSS`,
  "clusterBackups.none": "No backups yet.",
  "clusterBackups.newest": (shown: number, total: number) => `The newest ${shown} of ${total}.`,
  "clusterBackups.now": "Back up now",
  "clusterBackups.items": (done: number, total?: number | null) =>
    total && total !== done
      ? `${done.toLocaleString("en")} of ${total.toLocaleString("en")} items`
      : `${done.toLocaleString("en")} ${done === 1 ? "item" : "items"}`,
  "clusterBackups.keptUntil": (date: string) => `kept until ${date}`,
  "clusterBackups.errors": (n: number) => plural(n, "error", "errors"),
  "clusterBackups.warnings": (n: number) => plural(n, "warning", "warnings"),
  "clusterBackups.failure.invalid": "Velero refused the backup's settings.",
  "clusterBackups.failure.itemsFailed":
    "Some objects or files on disks weren't copied. The rest is saved. Velero's logs for this backup name each one.",
  "clusterBackups.failure.other": "The backup failed.",
  "clusterBackups.problem.restoreNone": "Choose at least one namespace.",
  "clusterBackups.restoreGoneAction": "Restore deleted project",
  "clusterBackups.deletedChoice": (name: string) => `${name} (deleted)`,
  "clusterBackups.download": "Download backup",
  "clusterBackups.restoreFrom": "Project to restore",
  "clusterBackups.chooseProject": "Choose a project",
  "clusterBackups.copyName": "New project name",
  "clusterBackups.problem.intoTaken": "Choose a name no project uses.",
  "clusterBackups.openCopy": "Open project",
  "clusterBackups.openOriginal": "Open original project",
  "clusterBackups.plan.copy": (source: string) => `Restore ${source} from backup`,
  "clusterBackups.copy.into": (source: string, into: string) =>
    `The backup is restored to a new project, ${into}. ${source} stays as it is.`,
  "clusterBackups.copy.keep": (source: string) =>
    `The original project ${source} is kept. Delete it when you no longer need it.`,
  "clusterBackups.copy.webhooks": (source: string) =>
    `Auto-deploy and Git webhooks still go to ${source}.`,
  "clusterBackups.copy.sameName": (source: string) =>
    `${source} no longer exists, so the backup goes back under its own name. If someone creates it again before you apply, the restore is refused.`,
  "clusterBackups.copy.domainsStay": (source: string, into: string) =>
    `Domains stay on ${source}. In ${into}, replace any service addresses that point to ${source}.`,
  "clusterBackups.copy.domainsLast": (routes: string) =>
    `Domains stay out of the restore (${routes}). Once you've checked the project, bring them back with "Bring domains back".`,
  "clusterBackups.copy.domainsLastAny":
    'Domains stay out of the restore. Once you\'ve checked the project, bring them back with "Bring domains back".',
  "clusterBackups.copy.cronJobs": (n: number) =>
    `${plural(n, "scheduled job starts", "scheduled jobs start")} paused, so nothing runs twice. Resume each on its page when the new project is ready:`,
  "clusterBackups.copy.unread": (reason: string) => `Couldn't list the backup contents. ${reason}`,
  "clusterBackups.attach.action": "Bring domains back",
  "clusterBackups.attach.title": (to: string) => `Bring domains back to ${to}`,
  "clusterBackups.attach.hosts": (hosts: string, to: string) =>
    `${hosts} come back to ${to} from the backup.`,
  "clusterBackups.attach.brief": "Certificates for these domains are requested again.",
  "clusterBackups.attach.held": (hosts: string, project: string) =>
    `${project} serves ${hosts} right now. Remove them there first, then bring the domains back.`,
  "clusterBackups.thing.ConfigMap": (name: string) => `the rule ${name} that pauses scheduled jobs`,
  "clusterBackups.thing.Restore": (name: string) => `restore ${name}, which starts now`,
  "clusterBackups.plan.location": "Set where backups go",
  "clusterBackups.plan.schedule": "Set the backup schedule",
  "clusterBackups.plan.pause": "Pause backups",
  "clusterBackups.plan.resume": "Resume backups",
  "clusterBackups.plan.now": "Back up now",
  "clusterBackups.plan.create": (what: string) => `Adds ${what}.`,
  "clusterBackups.plan.patch": (what: string) => `Changes ${what}.`,
  "clusterBackups.plan.delete": (what: string) => `Removes ${what}.`,
  "clusterBackups.plan.nothing": "Nothing to change.",
  "clusterBackups.plan.keysHidden": "The keys go into a secret and aren't shown here.",
  "clusterBackups.thing.Secret": "the storage keys",
  "clusterBackups.thing.caSecret": "the CA certificate",
  "clusterBackups.thing.BackupStorageLocation": "where backups go",
  "clusterBackups.thing.Schedule": "the schedule",
  "clusterBackups.thing.Backup": (name: string) => `backup ${name}, which starts now`,
  "clusterBackups.thing.Namespace": (name: string) => `project ${name}`,
  "clusterBackups.kube.keys": "Keys",
  "clusterBackups.advanced": "Advanced",
  "clusterBackups.cause.failedRun": "Backup failed",
  "clusterBackups.cause.accessDenied": (name: string) => `${name} refused the keys`,
  "clusterBackups.cause.notFound": (name: string) => `${name} has no such bucket`,
  "clusterBackups.cause.unreachable": (name: string) => `Can't reach ${name}`,
  "clusterBackups.cause.other": (name: string) => `${name} can't be used`,
  "clusterBackups.cause.since": (what: string, since: string) =>
    `${what}. No new backup since ${since}`,
  "clusterBackups.cause.serverDown": "Velero isn't running, so scheduled backups don't run",
  "clusterBackups.cause.noLocation": "Nowhere to keep backups yet, so projects have none",
  "clusterBackups.cause.noSchedule": "No schedule, so nothing is backed up on its own",
  "clusterBackups.cause.failed": "The last backup failed",
  "clusterBackups.cause.partial": "The last backup left some items out",
  "clusterBackups.cause.paused": "The schedule is paused",
  "clusterBackups.cause.scheduleRefused": "The schedule isn't valid, so no backups run",
  "clusterBackups.cause.missed": "Scheduled backups have stopped",
  "clusterBackups.cause.timesUnknown": (schedule: string) =>
    `Couldn't read when ${schedule} runs. The backup history below lists the time of each backup.`,
  "clusterBackups.cause.data": (n: number) => `Backups fail in ${plural(n, "project", "projects")}`,
  "clusterBackups.cause.unknown": "Backup status unavailable. See the run history below.",
  "clusterBackups.cause.otherKey": "Some backups need the backup key they were made with",
  "clusterBackups.cause.otherKeyFix": "To restore them, put that key back in Velero.",
  "clusterBackups.cause.unread": "Velero can't read some backups in the bucket",
  "clusterBackups.cause.waiting": "No backup has finished yet",
  "clusterBackups.cause.running": "Backing up",
  "clusterBackups.cause.ok": "Backups are running as planned",
  "clusterBackups.cause.next": (at: string) => `Next backup ${at}`,
  "clusterBackups.cause.affects": (n: number) => `Affects ${plural(n, "project", "projects")}.`,
  "clusterBackups.cause.affectsProjects": (n: number, names: string) =>
    `Affects ${plural(n, "project", "projects")}: ${names}.`,
  "clusterBackups.cause.told": (channels: string) => `A notice goes to ${channels}.`,
  "clusterBackups.cause.nobody": "Nobody is notified.",
  "clusterBackups.step.updateKeys": "Update the keys",
  "clusterBackups.step.checkLocation": "Check the location",
  "clusterBackups.step.addLocation": "Set a location",
  "clusterBackups.step.addSchedule": "Set a schedule",
  "clusterBackups.step.resume": "Resume backups",
  "clusterBackups.step.backupNow": "Back up now",
  "clusterBackups.step.openVelero": "Open Velero",
  "clusterBackups.step.details": "See why",
  "clusterBackups.step.openProject": "Open the project",
  "clusterBackups.table.name": "Name",
  "clusterBackups.table.actions": "Actions",
  "clusterBackups.table.title": "Projects",
  "clusterBackups.table.restorableTo": "Can restore to",
  "clusterBackups.table.canRestoreTo": (at: string) => `Can restore to ${at}`,
  "clusterBackups.table.missing": "Data without a backup",
  "clusterBackups.table.without": (names: string) => `Without ${names}`,
  "clusterBackups.table.deleted": "Deleted",
  "clusterBackups.table.none": "No backup to restore",
  "clusterBackups.table.partial": (at: string) => `${at}, some items missing`,
  "clusterBackups.table.coverageUnknown":
    "Some backup records couldn’t be read. Open the project’s backups for details.",
  "clusterBackups.table.unread": "Couldn't read",
  "clusterBackups.table.failed": "The last backup failed",
  "clusterBackups.table.failing": (names: string) => `Backups of ${names} fail`,
  "clusterBackups.table.findingDeleted": "Looking for deleted projects…",
  "clusterBackups.table.deletedUnread": (reason: string) =>
    `Couldn't look up deleted projects. ${reason}`,
  "clusterBackups.table.otherKey":
    "Deleted projects in backups made with another key aren't listed.",
  "clusterBackups.table.searched": (n: number, total: number) =>
    `Searched the latest ${n} of ${total} backups for deleted projects.`,
  "clusterBackups.table.empty": "No projects yet.",
  "clusterBackups.form.backupGone": "This backup is gone. Choose another one.",
  "clusterBackups.form.chooseBackup": "Choose a backup",
  "clusterBackups.form.noProjects": "This backup holds no project to restore.",
  "clusterBackups.form.aProject": "a project",
  "clusterBackups.form.create": (into: string, source: string) =>
    `Make the new project ${into}; ${source} keeps running`,
  "clusterBackups.form.recreate": (source: string) => `Make ${source} again under its own name`,
  "clusterBackups.form.copy": "Restore services, settings, and backed-up files",
  "clusterBackups.form.copyNoFiles": "Restore its services and settings",
  "clusterBackups.form.pause": (step: string) => `${step}; scheduled jobs stay paused`,
  "clusterBackups.form.domains": "Domains stay on the original project",
  "clusterBackups.form.domainsGone": "Bring domains back when the services are running",
  "clusterBackups.form.missing": (names: string) => `No complete backup includes ${names}`,
  "clusterBackups.form.missingBody":
    "If you need this data, copy it from the original project before deleting it.",
  "clusterBackups.form.noFiles": "This backup doesn't include the files of every disk",
  "clusterBackups.form.noFilesBody": "For files you need, restore the disk from its own backup.",
  "clusterBackups.form.partial":
    "Some items failed to back up. Choose a complete backup to restore them.",
  "clusterBackups.done.running": (name: string) => `Restoring ${name}`,
  "clusterBackups.done.title": (name: string) => `${name} is restored`,
  "clusterBackups.done.failed": (name: string) => `Restoring ${name} failed`,
  "clusterBackups.done.cron": "Scheduled jobs are paused",
  "clusterBackups.done.cronBody":
    "Stop the original jobs before resuming them in the new project to avoid duplicate runs.",
  "clusterBackups.done.domains": (source: string) => `Domains stay on ${source}`,
  "clusterBackups.done.domainsBody": (into: string) =>
    `In ${into}, replace any addresses that still point to the original project on each service’s page.`,
  "clusterBackups.done.domainsGone": "Domains aren't connected yet",
  "clusterBackups.done.domainsGoneBody": "Bring them back once the project works.",
  "clusterBackups.settings.allProjects": "every project",
  "clusterBackups.settings.title": "Settings",
  "clusterBackups.settings.notice": "Failure notice",
  "clusterBackups.settings.noticeNobody": "Nobody is told when a backup fails.",
  "clusterBackups.settings.noticeTold": (channels: string) =>
    `A failed backup sends a notice to ${channels}`,
  "clusterBackups.settings.noticeUnknown":
    "Couldn't read notification settings. Open cluster settings to see who gets alerts.",
  "clusterBackups.settings.setNotice": "Set up notices",
  "clusterBackups.settings.method": "How each kind of data is backed up",
  "clusterBackups.history.title": "History",
  "clusterBackups.history.allProjects": "all projects",
  "clusterBackups.history.backedUp": (what: string) => `Backed up ${what}`,
  "clusterBackups.history.partial": "Some items weren't backed up",
  "clusterBackups.history.restoredPartly": (backup: string, into: string) =>
    `Restored part of ${into} from the backup of ${backup}`,
  "clusterBackups.history.unreadable": "Couldn't read this backup. Open the record to see why.",
  "clusterBackups.history.unknown": "Velero hasn't reported a result. Open the record for details.",
  "clusterBackups.history.restored": (backup: string, into: string) =>
    `Restore of ${into} from the backup of ${backup}`,
  "clusterBackups.history.domains": (backup: string, into: string) =>
    `Restore of the domains of ${into} from the backup of ${backup}`,
  "clusterBackups.history.more": "Show older entries",
  "clusterBackups.history.otherKey": (n: number, newest: string) =>
    `Velero needs the earlier key to list ${plural(n, "more backup", "more backups")} in the bucket. Newest: ${newest}`,
  "clusterBackups.history.unread": (n: number, newest: string) =>
    `Velero can't read ${plural(n, "more backup", "more backups")} in the bucket. Newest: ${newest}`,
  "clusterBackups.history.menu": (at: string) => `Actions for ${at}`,
  "clusterBackups.history.details": "Details",
  "clusterBackups.history.restore": "Restore from this backup",
  "clusterBackups.history.items": "Items",
  "clusterBackups.history.size": "Size",
  "clusterBackups.history.problems": "Problems",
  "clusterBackups.history.source": "Backup",
  "clusterBackups.setup.title": "Turn on backups",
  "clusterBackups.setup.body":
    "Every project is saved outside the cluster each day, so you can recover from a mistake or a broken server.",
  "clusterBackups.setup.installs": (time: string, days: number) =>
    `Installs Velero. ${time}, kept for ${plural(days, "day", "days")}`,
  "clusterBackups.project.label": "Cluster backups",
  "clusterBackups.project.lastFailed": (ago: string) =>
    `The last backup, ${ago}, didn't finish. Open backups to see why.`,
  "clusterBackups.project.last": (ago: string) =>
    `Last backed up ${ago}, with the cluster's backups.`,
  "clusterBackups.project.waiting": "In the cluster's backups. None has run yet.",
  "clusterBackups.project.notCovered": "Not in the cluster's backups.",
  "clusterBackups.project.noVelero": "The cluster has no backups set up.",
  "clusterBackups.project.open": "Open cluster backups",
  "notify.title": "Notifications",
  "notify.what": "Viewing the notification channels",
  "notify.notInstalled": "Notifications need alerting",
  "notify.notInstalledBody":
    "Alerts come from the metrics component (VictoriaMetrics), which watches builds, rollouts, crashes, databases, backups, disks, and certificates. Install it from Components, then come back here to add a channel.",
  "notify.install": "Install metrics",
  "notify.rules.missing":
    "Zeabur OSS alert rules aren't installed, so channels receive only alerts from other rules.",
  "notify.rules.outdated":
    "The alert rules are from another version of Zeabur OSS, so some events may not reach channels.",
  "notify.rules.missingApply": "Install rules",
  "notify.rules.outdatedApply": "Update rules",
  "notify.add": "Add channel",
  "notify.test": "Send test notification",
  "notify.testSent": (name: string) => `Test sent to ${name}. It arrives in a minute or two.`,
  "notify.more": (name: string) => `More actions for ${name}`,
  "notify.edit": "Edit",
  "notify.kept": "Unchanged",
  "notify.keptHint": "Leave empty to keep the saved value.",
  "notify.tokenForDestination":
    "Leave empty to keep the saved token. If you change where it sends, enter the token too.",
  "notify.topicWithServer":
    "To change where it sends, enter both the server and the topic, even for https://ntfy.sh. Leave both empty to keep them.",
  "notify.remove": "Remove",
  "notify.unmanaged": "Created outside Zeabur OSS. Change it where it was created.",
  "notify.events": "When to notify",
  "notify.noEvents": "Choose at least one",
  "notify.name": "Name",
  "notify.nameHint": (max: number) =>
    `Use up to ${max} lowercase letters, digits, or hyphens in total, starting with a letter.`,
  "notify.nameProblem": "Use lowercase letters, digits, and hyphens, starting with a letter.",
  "notify.sendTo": "Send to",
  "notify.optional": (label: string) => `${label} (optional)`,
  "notify.chatIdProblem": "Enter a nonzero integer, such as -1001234567.",
  "notify.fix.secretMissing": "enter its URL or token again",
  "notify.fix.scheme": "the URL must start with https:// or http://",
  "notify.fix.url": "the URL isn't complete",
  "notify.fix.required": "a required field is empty",
  "notify.fix.port": "the SMTP server needs a port, such as smtp.example.com:587",
  "notify.kind.slack": "Slack",
  "notify.kind.discord": "Discord",
  "notify.kind.telegram": "Telegram",
  "notify.kind.email": "Email",
  "notify.kind.webhook": "Webhook",
  "notify.kind.ntfy": "ntfy",
  "notify.kind.other": "Other",
  "notify.field.webhookUrl": "Webhook URL",
  "notify.field.botToken": "Bot token",
  "notify.field.chatId": "Chat ID",
  "notify.field.to": "To",
  "notify.field.from": "From",
  "notify.field.smarthost": "SMTP server",
  "notify.field.username": "SMTP username",
  "notify.field.password": "SMTP password",
  "notify.field.url": "URL",
  "notify.field.bearerToken": "Bearer token",
  "notify.field.server": "Server",
  "notify.field.topic": "Topic",
  "notify.field.accessToken": "Access token",
  "notify.hint.slack": "From an incoming webhook of your Slack app. It starts with https://.",
  "notify.hint.discord": "From the channel's settings → Integrations → Webhooks.",
  "notify.hint.ntfyServer": "Leave empty for ntfy.sh.",
  "notify.hint.smarthost": "Host and port, such as smtp.example.com:587. TLS is required.",
  "notify.hint.chatId": "A number. Group chats start with -100.",
  "notify.event.build-failed": "Build failed",
  "notify.event.build-succeeded": "Build succeeded",
  "notify.event.crash-loop": "Crash loop",
  "notify.event.out-of-memory": "Out of memory",
  "notify.event.database-unhealthy": "Database unhealthy",
  "notify.event.backup-failed": "Backup failed",
  "notify.event.volume-almost-full": "Disk almost full",
  "notify.event.certificate": "Certificate expiring or not issued",
  "notify.event.domain-down": "Domain down",
  "notify.event.node-not-ready": "Server not ready",
  "notify.event.runtime-security": "Runtime security (Falco)",
  "notify.plan.edit": (name: string) => `Edit channel ${name}`,
  "notify.action.edit": "Save changes",
  "notify.hint.hidden": "It isn't shown again after you save it.",
  "notify.action.remove": "Remove channel",
  "notify.action.rules": "Write rules",
  "notify.plan.remove": (name: string) => `Remove channel ${name}`,
  "notify.plan.rules": "Zeabur OSS alert rules",
  "notify.plan.create": (what: string) => `Adds ${what}.`,
  "notify.plan.patch": (what: string) => `Changes ${what}.`,
  "notify.plan.delete": (what: string) => `Deletes ${what}.`,
  "notify.plan.nothing": "Nothing to change.",
  "notify.plan.hidden": "The URL and tokens go into a secret and aren't shown here.",
  "notify.thing.channel": (name: string) => `channel ${name}`,
  "notify.thing.secret": "the channel's URL and tokens",
  "notify.thing.rules": "Zeabur OSS alert rules",

  // Databases
  // Create service
  "createService.search": "Search apps, or paste a Git URL or image",
  "createService.code": "Deploy your code",
  "createService.apps": "Ready-made apps",
  "createService.nothing": (query: string) =>
    `Nothing matches “${query}”. To run a Docker image, paste its name with a tag, like acme/web:1.4.`,
  "createService.yaml": "Create from YAML",
  "createService.yamlHint": "Paste Kubernetes YAML to create any object.",
  "createService.yamlOpen": "Open editor",
  "deploy.willBeCreated": "Will be created",
  "deploy.name": "Name",
  "deploy.domain": "Domain",
  "deploy.domainReady": "You can use this one as it is, or enter your own.",
  "deploy.domainOwn": "Point this domain's DNS at your cluster before people open it.",
  "deploy.domainHttps": "Domain. Its HTTPS certificate is issued automatically.",
  "deploy.domainHttp": "Domain, over HTTP only.",
  "deploy.database": (engine: string) => `${engine}, used only by this app`,
  "deploy.storage": "Object storage, used only by this app",
  "deploy.helper": "Runs alongside the app",
  "deploy.helpers": (n: number) => `${n} more services`,
  "deploy.notes": "Good to know",
  "deploy.title.git": "Deploy from Git",
  "deploy.title.upload": "Deploy a folder",
  "deploy.title.image": "Deploy a Docker image",
  "deploy.title.compose": "Deploy with Docker Compose",
  "deploy.title.objectStorage": "Create object storage",
  "deploy.unknown": (what: string) => `Zeabur OSS has no form called ${what}`,
  "deploy.public": "Open to the internet",
  "deploy.size": "Disk size",
  "deploy.fromGit": "Starts once the build finishes. Each push updates it.",
  "deploy.fromUpload": "Starts once the build finishes.",
  "deploy.fromImage": "Runs this image.",
  "deploy.databaseOf": (engine: string, version: string, size: string) =>
    `${engine} ${version}, ${size}`,
  "deploy.storageOf": (size: string) => `Object storage, ${size}`,
  "deploy.oneReplica":
    "One replica: nothing takes over if it fails. Set up backups after you create it.",
  "deploy.composeServices": "The services in the Compose file",
  "deploy.composeLater": "Each one is listed here once the file is read.",
  "deploy.yaml": "View YAML",
  "deploy.yamlTitle": "YAML of this deployment",
  "deploy.secretHint": "Saved as a secret in this project.",
  "deploy.secretName": (label: string) => `Name of the secret for ${label}`,
  "deploy.oneCopy": (name: string) =>
    `This project already has ${name}, and it can hold only one. You can upgrade it here. To run another, deploy it in a different project.`,
  "deploy.unknownTemplate": (id: string) => `There is no template called ${id}`,
  "signIn.account": "Account",
  "signIn.password": "Initial password",
  "add.image": "Docker image",
  "add.advanced": "Advanced",
  "add.yaml": "From YAML…",
  "add.field.image": "Image",
  "add.field.port": "Port",
  "add.portHint": "Leave empty for a background service that takes no connections.",
  "add.portRead": (port: string) => `Port ${port}, read from the image.`,
  "add.portChoose": (ports: string, port: string) =>
    `The image declares ports ${ports}; using ${port}.`,
  "add.portDeclared": (ports: string) => `The image declares ${ports}.`,
  "add.portUse": (port: string) => `Use ${port}`,
  "add.portNoPlatform": (platforms: string) =>
    `The image is built only for ${platforms}, which this cluster's servers can't run.`,
  "add.portUnreadable.not-found":
    "The image registry has no such image. Check the name and tag, or enter the port.",
  "add.portUnreadable.unauthorized":
    "The image registry needs credentials to read this image. Add them under “Private image registry”, or enter the port.",
  "add.portUnreadable.private-address":
    "This registry is on a private network. Enter the port the image listens on, then deploy. To have it filled in, ask an administrator to allow this registry.",
  "add.portUnreadable.other": "Couldn't read the image's port. Enter the port it listens on.",
  "add.noTag": "Without a tag the registry serves latest, which is hard to track later.",
  "add.problem.image.empty": "Enter the image to run.",
  "add.problem.image.invalid": "An image reference, like ghcr.io/acme/web:1.4.",
  "add.problem.name.empty": "Enter a name.",
  "add.problem.name.invalid": "Lowercase letters, digits, and hyphens, starting with a letter.",
  "add.problem.name.long": "At most 40 characters.",
  "add.problem.name.taken": "Something in this project already has this name.",
  "add.problem.port.missing":
    "Enter the port the app listens on, or turn off access from the internet.",
  "add.problem.port.mismatch": "PORT and the service port differ. Use the same number for both.",
  "add.problem.zeroReplicas":
    "Can't import a service with 0 replicas. Leave it out of the file, or set it to 1 and pause it after import.",
  "add.problem.port.invalid": "A port from 1 to 65535.",
  "add.problem.host.empty": "Enter the domain.",
  "add.problem.host.invalid": "A domain name, like web.example.com.",
  "add.httpOnly":
    "This URL is HTTP only. An administrator can name a cert-manager issuer to make it HTTPS.",
  "add.noPublicUrl": "You don't have permission to add a public domain in this project.",
  "add.more": "More settings",
  "add.variables": "Variables",
  "add.variablesHint": "KEY=value lines, as in a .env file.",
  "add.variablesBad": (lines: string) => `Not KEY=value: line ${lines}.`,
  "add.variablesSecret": (name: string) => `Keep the values in secret ${name}`,
  "add.volume": "Disk",
  "add.volumePath": "Mount path",
  "add.volumeSize": "Disk size",
  "add.volumeRecreate":
    "With a disk the service runs one replica, and an update stops the old replica before the new one starts: the disk mounts on one server at a time.",
  "add.problem.volumePath": "An absolute path, like /data.",
  "add.replicas": "Replicas",
  "add.replicasFixed": "One, because of the disk.",
  "add.registry": "Private image registry",
  "add.registryServer": "Image registry address",
  "add.registryUser": "Username",
  "add.registryPassword": "Password",
  "add.problem.registry": "Enter the image registry address, username, and password.",
  "add.noSecrets":
    "You don't have permission to create secrets in this project, so environment variables go directly in the Deployment and private image registries aren't available.",
  "add.noVolume": "You don't have permission to add disks in this project.",
  "add.fullYaml": "Full YAML",
  "add.patchHint":
    "Edit the generated operations in order. Keep name tests before list edits. Remove an override to use the template default.",
  "add.patchError": "Check the patch paths, operation order, and tests.",
  "add.pinValue": "Pin current value",
  "add.followTemplate": "Restore template default",
  "add.exportDocs": "Export the YAML and apply it yourself",
  "add.exportDocsAnchor": "export-the-yaml-and-apply-it",
  "add.editYaml": "Edit as YAML",
  "add.planImage": (name: string) => `Deploy ${name}`,
  "add.group.services": "Services",
  "add.viewer.title": (project: string) => `You can't add services to ${project}`,
  "add.viewer.ask": "That needs a developer or admin role in the project. Ask an admin.",
  "add.group.data": "Databases and storage",
  "add.group.dataHint":
    "Passwords are generated for you, and the connection details can go straight into a service's variables.",
  "add.card.image": "Run an image from any image registry.",
  "add.card.compose": "Turn a Compose file into services.",
  "add.card.template": "Start from a ready-made app.",
  "add.card.postgresql": "Relational database",
  "add.card.mongodb": "Document database",
  "add.card.mysql": "Relational database",
  "add.card.mariadb": "MySQL-compatible",
  "add.card.dragonfly": "Redis-compatible cache",
  "add.card.objectStorage": "S3-compatible file storage",
  "add.palette.image": (project: string) => `Deploy an image in ${project}`,
  "add.palette.database": (engine: string, project: string) => `New ${engine} in ${project}`,
  "add.git": "Deploy from Git",
  "add.compose": "Docker Compose",
  "add.template": "App template",
  "add.templateGuide": "Setup guide",
  "add.templateNeeds": (cpu: string, memory: string) => `Needs ${cpu} and ${memory} of memory`,
  "add.installFirst": (names: string) => `Needs ${names}, which isn't installed yet`,
  "add.deployServices": "Services to deploy",
  "add.templateDefault": "Template defaults",
  "add.configureService": (name: string) => `Configure ${name}`,
  "add.serviceChanged": "The service list changed. Cancel and choose a service again.",
  "add.identityError":
    "Keep the object’s API version, kind, name, namespace, and template metadata.",
  "add.previousYaml": "Your previous YAML",
  "add.needsReview": "Resolve the conflicting changes",
  "add.changedObject":
    "The template and your edits changed the same setting. Edit the new YAML, or choose Reset object to discard your previous edits.",
  "add.removedObject":
    "This object is no longer in the template. Restore your previous inputs or discard the edits to this object.",
  "add.settingChange": (name: string, before: string, after: string) =>
    `${name} ${before} → ${after}`,
  "add.volumeName": (name: string) => `Disk ${name}`,
  "add.databaseName": (name: string) => `MariaDB data ${name}`,
  "add.objectReview": (name: string) => `Edited ${name}.`,
  "add.objectFields": "Edit fields",
  "add.resetObject": "Reset object",
  "add.templateDeploy": (name: string) => `Deploy ${name}`,
  "add.recordRelease": "Save deployment history",
  "add.recordNote":
    "Keep the settings and YAML edits of each deployment, so you can go back to an earlier one.",
  "add.releaseDifference": (workload: string, recorded: string) =>
    `v${workload} is running, but the last recorded deployment is v${recorded}.`,
  "add.releaseVersion": (n: string) => `Current deployment: v${n}`,
  "add.releaseAction": "Deployment action",
  "add.replayNote": "An upgrade keeps the YAML edits you made.",
  "add.restoreTitle": (n: string) => `Restore settings from v${n}`,
  "add.restoreNote":
    "This reads that version's secrets and deploys its settings as a new version. It doesn't restore disk data or generated passwords.",
  "add.releaseUnreadable":
    "Couldn't read this template's deployment history, so you can't update it here. Check that you can view ConfigMaps in this project.",
  "add.templateUpgrade": (name: string) => `Upgrade ${name}`,
  "add.templateCopy": "Deployment",
  "add.copyAction": "Deployment action",
  "add.updateCopy": "Update existing",
  "add.updateTarget": (name: string) => `Updating ${name}.`,
  "add.copyHint": "Enter a unique deployment name.",
  "add.copyTaken": "This name is already in use. Choose another name.",
  "confirm.namedTemplate": (template: string, name: string) =>
    `Create ${name} from the ${template} template.`,
  "add.newCopy": "Create deployment",
  "add.templateDeployed": "Deployed in this project",
  "add.templateUpgradeBody":
    "The upgrade deploys the template's latest version with these values. A field that differs from the template keeps its current value unless you choose the template's in the next step.",
  "add.templateMissingBody": (many: boolean) =>
    `This app won't run without ${many ? "them" : "it"}. Install ${many ? "them" : "it"} on the cluster, then come back to deploy.`,
  "add.templateUnknown": (names: string) =>
    `This template needs ${names}. Couldn't read whether it's installed. If it isn't, you'll be told before you deploy.`,
  "add.templateNoIssuer":
    "This app needs HTTPS, but no certificate issuer is set. An administrator can set one with --cluster-issuer when starting Zeabur OSS.",
  "plan.generated": (secrets: string) =>
    `Passwords and keys are generated when you apply and kept in secret ${secrets}.`,
  "add.templateInputEmpty": "Fill this in.",
  "add.templateInputInvalid": (pattern: string) =>
    `Doesn't match the expected format (${pattern}).`,
  "add.templateInputChoice": "Pick one of the choices.",
  "add.templateInputBoolean": "The value must be true or false.",
  "add.templateInputList": 'The value must be a list, such as ["a", "b"].',
  "add.templateInputNumber": (min?: number, max?: number) =>
    min !== undefined && max !== undefined
      ? `Enter a whole number from ${min} to ${max}.`
      : min !== undefined
        ? `Enter a whole number of at least ${min}.`
        : max !== undefined
          ? `Enter a whole number of at most ${max}.`
          : "Enter a whole number.",
  "add.templateInputLength": (n: number) => `Use at most ${n} characters.`,
  "add.templateInputUnset": "Not set",
  "add.templateInputPick": "Choose one",
  "add.templateOptional": "Optional",
  "add.createTemplateSecrets": "Create template secrets",
  "add.secretBeforeUpgrade":
    "Create the new secrets first, then review the upgrade. The secrets remain in the project if you cancel the upgrade.",
  "add.templateSecretHint":
    "Your key is saved as a secret in this project. Pick one or create it here.",
  "add.templateRisksBody": "The template's author wrote these notes.",
  "add.templateRiskFix": "What to do",
  "add.composeFile": "Compose file",
  "add.composeHint":
    "Paste compose.yaml or upload it. The file isn't kept. Once imported, the services are edited like any other.",
  "add.composeUpload": "Upload file",
  "add.composeEnvFile": (path: string) => `Contents of ${path}`,
  "add.composeEnvHint":
    "The Compose file reads its variables from this file. Leave it empty to skip them.",
  "add.composeUnset": (names: string) =>
    `Without values, ${names} will be empty. Paste the .env file that sets the missing values.`,
  "add.composeNoEnvFile": (paths: string) =>
    `${paths} wasn't given; its variables are left out. Add them under Variables after import.`,
  "add.composeServices": (count: number) => `Services (${count})`,
  "add.composeManaged": (engine: string) => `Create ${engine} run by its operator`,
  "add.composeManagedHint": (image: string) =>
    `Instead of ${image}. Other services' connection variables point at it.`,
  "add.composeManagedAll": (count: number) => `Replace all ${count} with operator-run services`,
  "add.composeDiff.version": (image: string, version: string) =>
    `The operator doesn't offer the version of ${image}, so it runs ${version}.`,
  "add.composeDiff.command": "Its command isn't used; the operator starts it.",
  "add.composeDiff.ports": (to: string, from: string) => `Listens on ${to}, not ${from}.`,
  "add.composeDiff.volumes": (paths: string, gib: number) =>
    `Its volume at ${paths} isn't used: it starts empty on a new ${gib} GiB disk. Data isn't copied.`,
  "add.composeDiff.variables": (names: string) =>
    `${names} aren't used: the operator makes its own credentials.`,
  "add.composeDiff.instances": (from: number, to: number) =>
    `Runs ${plural(to, "replica", "replicas")}, not ${from}.`,
  "add.composeKept.notInstalled": (image: string, engine: string) =>
    `Runs ${image} as it is: the ${engine} operator isn't installed. Install it in Components to have it run by the operator.`,
  "add.composeKept.unknown": (image: string, engine: string) =>
    `Couldn't read whether the ${engine} operator is installed, so ${image} runs directly. To have the operator manage it, install it in Components first.`,
  "add.composeKept.role": (image: string) =>
    `Runs ${image} as it is: your role can't create databases in this project.`,
  "add.composeBuildOnly": "Not created: it has no image, only build:. Deploy it from Git instead.",
  "add.composePorts": (ports: string) => `Listens on ${ports}`,
  "add.composeVolumes": (paths: string) => `Disk at ${paths}, 1 GiB each; grow it later`,
  "add.composeWaits": (names: string) => `Starts once ${names} accept connections`,
  "add.composeSecurity":
    "The services use Compatible security, because most Compose images run as root.",
  "add.composeMention": (variable: string, service: string) =>
    `${variable} names ${service} in a form that isn't rewritten. Check it after import.`,
  "add.problem.compose": "Paste the contents of a Compose file.",
  "add.composePlan": (count: number) => `Import ${plural(count, "service", "services")}`,
  "add.composeFinding.privileged":
    "privileged is left out: a container doesn't get full access to the server.",
  "add.composeFinding.hostNetwork":
    "network_mode: host is left out: the service has its own network address.",
  "add.composeFinding.hostPid":
    "pid: host is left out: the service can't see the server's processes.",
  "add.composeFinding.devices":
    "devices is left out: the container won't have access to the server's devices.",
  "add.composeFinding.capAdd": (capabilities: string) =>
    `cap_add (${capabilities}) is left out: a service can't get more Linux capabilities.`,
  "add.composeFinding.dockerSocket": (source: string) =>
    `${source} isn't mounted: the Docker socket controls the whole server, and servers may not run Docker.`,
  "add.composeFinding.ambiguous": (variable: string, services: string) =>
    `${variable} matches several services (${services}). Zeabur keeps its value. Check which service to use.`,
  "add.composeFinding.tmpfs": (target: string) =>
    `The service starts without a separate temporary folder at ${target}. Files written there go into the container's own file system.`,
  "add.composeFinding.hostPath": (source: string, target: string) =>
    `${source} is on the Docker host. After import, open Files on the service to add a config file at ${target}. Use a disk for other data.`,
  "add.composeFinding.healthcheck":
    "healthcheck is left out: the check tests whether the first port accepts connections. Change the check in Settings.",
  "add.composeFinding.build": (image: string) =>
    `build: is left out and ${image} is pulled. If the image is only built locally, deploy it from Git instead.`,
  "add.composeFinding.udpPort": (port: string) =>
    `UDP port ${port} is left out: the service's Kubernetes Service carries TCP only.`,
  "add.composeFinding.sharedVolume": (volume: string) =>
    `Services share the volume ${volume} in Compose, but each gets its own disk after import.`,
  "add.composeFinding.renamed": (from: string, to: string) =>
    `${from} is renamed ${to}, because names can only use lowercase letters, digits, and hyphens. Services that reach it as ${from} need the new name.`,
  "add.composeFinding.unreadable": (field: string) =>
    `${field} is left out: couldn't read its value to tell what permissions the service asks for.`,
  "add.field.repository": "Repository",
  "add.problem.repository.empty": "Enter the repository's address.",
  "add.problem.repository.invalid": "An HTTPS or SSH address, like https://github.com/acme/web.",
  "add.problem.repository.pending": "Checking the address…",
  "add.problem.repository.unread":
    "Couldn't check this address. Editing it automatically runs the check again.",
  "add.field.branch": "Branch",
  "add.problem.branch": "A branch name, like main.",
  "add.branchDefault": "Default branch",
  "add.field.method": "Build with",
  "add.method.railpack": "Railpack",
  "add.method.dockerfile": "Dockerfile",
  "add.method.auto": "Automatic",
  "add.method.agent": "Write a Dockerfile with AI",
  "add.methodHint.auto":
    "Uses the Dockerfile if there is one. Otherwise Railpack detects the language and builds it.",
  "add.methodHint.found": "Found a Dockerfile, so the build uses it.",
  "add.methodHint.railpack":
    "Detects the language and builds without a Dockerfile. Pick Dockerfile if the repository has one.",
  "add.methodHint.dockerfile":
    "Builds the Dockerfile in the root directory. Name another file under More settings.",
  "add.methodHint.agent":
    "AI reads the repository's code and writes a Dockerfile. Later builds use the same one.",
  "add.dockerfilePortHint": "The port the app listens on. Leave empty for a background service.",
  "add.agentPortHint":
    "The port the app listens on. The build page shows the port AI found. Leave empty for a background service.",
  "add.railpackPortHint":
    "Railpack apps listen on PORT, which is set to this port. Leave empty for a background service.",
  "add.access": "Repository access",
  "add.access.public": "Public repository",
  "add.access.deployKey": "Deploy key",
  "add.access.deployKeyHint":
    "An SSH key is generated for you to add to the repository with read-only access.",
  "add.access.token": "Access token",
  "add.access.tokenHint": "A token that can read the repository, used over HTTPS.",
  "add.source": "Source",
  "add.source.github": "GitHub",
  "add.source.url": "Git URL",
  "add.githubUnread": "Couldn't load the repository list. Enter a Git URL or try again later.",
  "add.githubSearch": "Search repositories",
  "add.githubEmpty": "No repository matches.",
  "add.githubListed": (date: string) =>
    `List from ${date}. Missing a repository? Ask a cluster admin to open it to this project again.`,
  "add.githubAccess": "Read through the cluster's GitHub App. Nothing else to set up.",
  "add.githubConnect.body":
    "Connect GitHub to pick a repository here. Private ones need no key or token.",
  "add.githubConnect.grant": (accounts: string) =>
    `The GitHub App is installed on ${accounts}. Connect it to this project to pick a repository.`,
  "add.githubConnect.ask":
    "To pick GitHub repositories here, ask a cluster admin to connect GitHub to this project.",
  "add.githubConnect.problem": "Couldn't find out from GitHub where the app is installed.",
  "add.githubConnect.settings":
    "To pick a repository here, finish a step in the cluster's GitHub setup first.",
  "add.githubConnect.action": "Connect GitHub",
  "add.githubConnect.look": "Check GitHub setup",
  "add.githubGrant": (account: string, project: string) => `Let ${project} use ${account}`,
  "add.problem.githubRepository": "Pick a repository.",
  "add.access.noSecrets":
    "You don't have permission to add secrets in this project, so only a public repository works here.",
  "add.deployKeyLater":
    "The key is generated when the service is created. Then add its public key to the repository.",
  "add.deployKeyMaking": "Creating the service. Its public key shows here next.",
  "add.deployKeyMade": "The service is created. It builds once the repository has this key.",
  "add.hostKeysRead": "Check host keys",
  "add.deployKeyPublic": "Public key",
  "add.deployKeyAdd": "Add this key to the repository's deploy keys, without write access.",
  "add.deployKeyOpen": (host: string) => `Open deploy keys on ${host}`,
  "add.keyscan": "Run on your computer",
  "add.keyscanHint":
    "Run it on a network you trust. Each key's fingerprint is then listed for you to compare with the ones the host's admin publishes.",
  "add.knownHosts": "Host keys (known_hosts)",
  "add.knownHostsHint":
    "Paste what the command prints. Zeabur Builder connects only to a host that holds one of these keys.",
  "add.hostKeys": "Host keys Zeabur Builder trusts",
  "add.hostKeysCheck":
    "Compare these fingerprints with the ones the Git host's admin publishes. Continue only when they match.",
  "add.problem.deployKey": "Check the host keys first.",
  "add.token": "Token",
  "add.problem.token": "Enter the username and token.",
  "add.field.directory": "Root directory",
  "add.directoryHint":
    "The folder to build, for a repository with several apps. Empty: the whole repository.",
  "add.problem.directory": "A folder in the repository, like apps/web.",
  "add.field.dockerfile": "Dockerfile",
  "add.dockerfileHint": "Relative to the root directory. Empty: Dockerfile.",
  "add.problem.dockerfile": "A file in the repository, like docker/Dockerfile.prod.",
  "add.buildVariables": "Build variables",
  "add.buildVariablesHint":
    "KEY=value lines that only the build reads, such as a registry token. They are passed as secrets and aren't kept in the image.",
  "add.buildVariablesDockerfile": "A Dockerfile reads one with RUN --mount=type=secret,id=KEY.",
  "add.gitAfter":
    "The first build starts when you apply. After that, each push to the branch starts deploying within about a minute.",
  "add.planGit": (name: string) => `Deploy ${name} from Git`,
  "add.card.git": "Build a Git repository and run it.",
  "add.palette.git": (project: string) => `Deploy from Git in ${project}`,
  "add.gitMissing.keel":
    "Needs the Keel component, which this cluster doesn't have and can't install on its Kubernetes version.",
  "add.gitMissing.registrySetting":
    "No image registry is configured for builds. Set builds.registry in the Helm chart.",
  "add.upload": "Upload a folder",
  "add.card.upload": "Build a folder from your computer and run it.",
  "add.palette.upload": (project: string) => `Upload a folder in ${project}`,
  "add.planUpload": (name: string) => `Deploy ${name} from a folder`,
  "upload.zone": "Folder to upload",
  "upload.drop": "Drop a folder, .zip or .tar.gz here",
  "upload.dropNote":
    "A .tar.gz keeps file permissions and symlinks. A folder or a .zip also works but loses both; only files that start with #! stay executable.",
  "upload.dropActive": "Drop to use it",
  "upload.choose": "Choose folder",
  "upload.chooseArchive": "Choose .zip or .tar.gz",
  "upload.reading": "Reading and packing the files…",
  "upload.ready": (files: number, size: string) =>
    `${plural(files, "file", "files")}, ${size} packed`,
  "upload.left": (n: number) =>
    `${plural(n, "file", "files")} left out by .gitignore, .dockerignore or .git.`,
  "upload.change": "Choose another",
  "upload.problem.folder": "Choose an archive or a folder.",
  "upload.problem.empty": "There are no files to build.",
  "upload.problem.packed": (largest: string) =>
    `The folder packs to more than 256 MiB. Leave the largest out in .gitignore: ${largest}.`,
  "upload.problem.unpacked": (largest: string) =>
    `The files add up to more than 1 GiB. Leave the largest out in .gitignore: ${largest}.`,
  "upload.problem.ignoreFile": (path: string) =>
    `Couldn't read ${path}. Check that you can open it and that it's UTF-8 text, then choose the folder again.`,
  "upload.problem.unreadable": (path: string) =>
    `Couldn't read ${path}. Check that you can open it, then choose the folder again.`,
  "upload.problem.archiveInvalid": "Couldn't read this archive.",
  "upload.problem.archiveLink": "This archive has a link that points outside the folder.",
  "upload.problem.archivePacked": "The archive is over 256 MiB.",
  "upload.problem.archiveBomb": "The archive holds more than 1 GiB once unpacked.",
  "upload.directoryHint": "The folder to build inside the upload. Empty: the whole upload.",
  "upload.methodHint.railpack":
    "Detects the language and builds without a Dockerfile. Pick Dockerfile if the folder has one.",
  "upload.methodHint.dockerfile":
    "Builds the Dockerfile in the folder's top level. Name another file under More settings.",
  "upload.methodHint.agent":
    "AI reads the folder's code and writes a Dockerfile. Later builds use the same one.",
  "upload.problem.directory": "A folder in the upload, like apps/web.",
  "upload.problem.dockerfile": "A file in the upload, like docker/Dockerfile.prod.",
  "upload.after":
    "The folder goes up as soon as you apply, and the first build starts once it is there. Keep this page open until the upload finishes. To build a new version, or if the upload stops, upload the folder again from the service.",
  "upload.keepOpen": "Keep this page open until the upload finishes.",
  "upload.stage.starting": "Getting ready to upload…",
  "upload.stage.sending": (sent: string, total: string) => `Uploading ${sent} of ${total}`,
  "upload.failed.starting": "Couldn't start the upload.",
  "upload.failed.sending": "Couldn't upload the folder.",
  "upload.retry": "Try again",
  "upload.sent": (build: string) => `Uploaded. ${build} is building.`,
  "upload.start": "Upload",
  "overview.building": "The image is being built. The service starts when the build finishes.",
  "overview.seeBuild": "See the build",
  "db.title": "Databases",
  "db.licence": (engine: string, licence: string) =>
    `${engine} is under ${licence}. The Business Source License doesn't allow offering it to others as a hosted database service.`,
  "db.field.name": "Name",
  "db.field.version": "Version",
  "db.field.members": "Replicas",
  "db.field.storage": "Storage per replica",
  "db.field.compute": "CPU and memory",
  "db.computeLater": "Change them in Settings once it runs.",
  "db.dragonflyMemory": (least: string) =>
    `Dragonfly runs a thread for each core of the CPU maximum, at least one, and each thread needs 320 MiB. Set at least ${least}.`,
  "db.sizeDetail": (cpu: string, memory: string, limit: string) =>
    `Each replica reserves ${cpu} and ${memory} of memory, and may use up to ${limit}.`,
  "db.name.empty": "Give it a name.",
  "db.name.invalid": "Lowercase letters, digits, and hyphens, starting with a letter.",
  "db.name.long": "At most 30 characters.",
  "db.name.taken": "A database or object storage in this project already has this name.",
  "db.updateSingle":
    "This database has one replica. It will be unavailable while the update restarts it.",
  "db.updateRolling": "The update restarts one replica at a time.",
  "db.automaticUpdates": "Automatic updates",
  "db.automaticUpdatesOff":
    "Patch releases no longer install on their own. When one is available, update here.",
  "db.automaticUpdatesHint": (single: boolean) =>
    `Checks for a patch release every day and installs it, ${single ? "with a short interruption" : "replacing one replica at a time"}. Each check sends Percona the database's ID, the Kubernetes version, the platform, the number of replicas, and which features are on.`,
  "db.noRedundancy": (backedUp: boolean) =>
    `With one replica, nothing takes over if it fails, and its data is on one disk.${backedUp ? "" : " Set up backups."}`,
  "db.replicaSetHint": "With three replicas, a replica set keeps running when one fails.",
  "db.rseq.set":
    "A memory setting was changed so this MongoDB 8 can start. It may run a little slower.",
  "db.rseq.missing":
    "On some Linux versions, MongoDB 8 starts only with a memory setting changed. This MongoDB doesn't have it yet. With it, MongoDB may run a little slower.",
  "db.rseq.fix": "Change setting",
  "db.rseq.plan": (name: string) => `Change the memory setting of ${name}`,
  "db.rseq.said": (name: string) =>
    `${name} takes the new setting (GLIBC_TUNABLES=glibc.pthread.rseq=1) and restarts one replica at a time.`,
  "db.onOneNode": "This cluster has one server, so the default is one replica.",
  "db.planCreate": (name: string) => `Create database ${name}`,
  "db.notInstalled": (engine: string) => `${engine} isn't installed in this cluster.`,
  "db.notFound": "This database isn't in the project",
  "db.state.ready": "Running",
  "db.state.degraded": "Degraded",
  "db.state.failed": "Failing",
  "db.state.paused": "Paused",
  "db.state.unknown": "Unknown",
  "db.membersReady": (ready: number, total: number) => `${ready}/${total} ready`,
  "db.tab.backups": "Backups",
  "db.delete": "Delete database",
  "db.componentUnfinished": (name: string) =>
    `${name} isn't fully installed, so a new database wouldn't start. Apply its changes first.`,
  "db.openComponent": (name: string) => `Open ${name}`,
  "db.noTemplate": (engine: string) =>
    `Couldn't read the ${engine} template from Zeabur Catalog. Try again in a moment.`,
  "db.storage.invalid": "A size such as 10 GiB.",
  "db.storage.shrink": (current: string) => `It can grow, not go below ${current}.`,
  "db.storage.operatorFixed": (engine: string) =>
    `The ${engine} operator doesn't expand the snapshot disk. Set its size when you create the database.`,
  "db.tabs": "Database sections",
  "db.fact.engine": "Engine",
  "db.fact.created": "Created",
  "db.fact.operator": "Operator says",
  "db.outside.username": "Read the username",
  "db.outside.password": "Read the password",
  "db.outside.refused": (reason: string) =>
    `The cluster will refuse port-forward for you. ${reason}.`,
  "db.outside.docs": "Steps to connect from your computer",
  "db.noDatabase":
    "This MySQL has no app database yet. Services connect as moco-writable, which can create one.",
  "db.export": "Export",
  "db.exportHint": (tool: string) =>
    `Runs ${tool} on the primary with your terminal access and downloads the dump it makes.`,
  "connect.usedBy": "Services that will use it (optional)",
  "connect.usedByHint": "The services you pick get the connection details as variables.",
  "connect.usedByPicked": (services: string, variable: string) =>
    `${services} will get ${variable}. Their replicas are replaced one at a time once it is ready.`,
  "connect.action": "Connect to a service",
  "connect.addToService": "Connect a database",
  "connect.title": (database: string) => `Connect ${database} to services`,
  "connect.titleService": (service: string) => `Add a database connection to ${service}`,
  "connect.planTitle": (database: string, services: string) => `Connect ${database} to ${services}`,
  "connect.database": "Database",
  "connect.services": "Services",
  "connect.noTargets": "No service in this project that you may change.",
  "connect.already": "Connected",
  "connect.variable": "Variable name",
  "connect.badName": "Letters, digits, and _, not starting with a digit.",
  "connect.extras": (names: string) => `Also add ${names}`,
  "connect.adds": "Variables added",
  "connect.note.postgresql": (secret: string) =>
    `The values stay in secret ${secret}; the service only points to them.`,
  "connect.note.url": (secret: string, url: string, password: string) =>
    `The password stays in secret ${secret}; ${url} takes it from ${password} when the service starts.`,
  "connect.taken": (name: string, service: string) => `${service} already has ${name}.`,
  "connect.override": (service: string, name: string, kind: string, source: string) =>
    `${kind} ${source} sets ${name}. ${service} will use the new value instead.`,
  "connect.unknown": (service: string, kind: string, source: string) =>
    `Can't tell which variable names ${service} imports from ${kind} ${source}.`,
  "connect.disconnect": "Disconnect",
  "connect.actionsFor": (name: string) => `Actions for ${name}`,
  "connect.disconnectTitle": (service: string, database: string) =>
    `Disconnect ${service} from ${database}`,
  "connect.disconnectNote": (database: string, secret: string) =>
    `Only the service's variables are removed. ${database} and its secret ${secret} stay.`,
  "connect.noApp": (database: string) =>
    `${database} has no app user with a generated password, so you can't connect it to a service here. Databases created in Zeabur OSS have one.`,
  "connect.noDatabases": "No database in this project can be connected.",
  "connect.waitsReady": (services: string, database: string) =>
    `${services} will keep running on the old version until ${database} is ready, then switch to the new version.`,
  "connect.readBy": (services: string) => `Connected to ${services}.`,
  "connect.used": "Services that use it",
  "connect.cannot": "Can't connect a service automatically",
  "connect.viewVariables": "View variables",
  "connect.wholeSecret": "Gets every value of the connection Secret",
  "connect.s3Variables": (n: number) => plural(n, "S3 variable", "S3 variables"),
  "connection.from": "Connect from",
  "connection.fromCluster": "In the cluster",
  "connection.fromComputer": "Your computer",
  "connection.needsRole": "Only the Developer role and above can see it.",
  "connection.forward": "Run this in a terminal and leave it running",
  "connection.pasteUri": "Connect with this connection string",
  "connection.fillS3": "Enter these in your S3 tool",
  "connection.needsKubectl": "Set up kubectl first.",
  "connect.none": "Not connected to a service yet",
  "connect.bucket": "Bucket",
  "connect.note.s3": (secret: string) =>
    `The keys stay in secret ${secret}; the service only points to them.`,
  "connect.noKey": (store: string) =>
    `${store} has no access key generated by Zeabur OSS, so you can't connect it to a service here. Object storage created in Zeabur OSS has one.`,
  "s3.title": "Object storage",
  "s3.engine": "SeaweedFS",
  "s3.tabs": "Object storage sections",
  "s3.new": "Create object storage",
  "s3.planCreate": (name: string) => `Create object storage ${name}`,
  "s3.name.empty": "Give it a name.",
  "s3.name.invalid": "Lowercase letters, digits, and hyphens, starting with a letter.",
  "s3.name.long": "At most 30 characters.",
  "s3.name.taken": "A database or object storage in this project already has this name.",
  "s3.field.bucket": "Bucket",
  "s3.bucketHint": "Optional. Add more later.",
  "s3.bucketRule": "3 to 63 lowercase letters, digits, dots, and hyphens.",
  "s3.bucket.empty": "Give it a name.",
  "s3.bucket.invalid":
    "3 to 63 lowercase letters, digits, dots, and hyphens, starting and ending with a letter or digit.",
  "s3.bucket.taken": "This store already has a bucket of this name.",
  "s3.updateRestarts":
    "The update restarts each part. You can't access your files during the restart.",
  "s3.updateNoReturn": (version: string) =>
    `After the update, you may not be able to go back to ${version}. Back up important files first.`,
  "s3.oneCopy": (server?: string) =>
    `The files are only on ${server ?? "one server"}. If that server fails, they are unavailable until it is back.`,
  "s3.noOperator": "To create object storage, install the SeaweedFS Operator.",
  "s3.refused": "You don't have permission to read object storage. Ask a cluster administrator.",
  "s3.empty": "No object storage yet.",
  "s3.notFound": "This object storage isn't in the project",
  "s3.bucketCount": (count: number) => (count === 1 ? "1 bucket" : `${count} buckets`),
  "s3.delete": "Delete object storage",
  "s3.endpoint": "Endpoint",
  "s3.region": "Region",
  "s3.accessKey": "Access key ID",
  "s3.secretKey": "Secret access key",
  "s3.browse": "Browse files",
  "s3.full": "Disk full",
  "s3.fullHint": "New files can't be uploaded. Existing files can still be downloaded.",
  "s3.buckets": "Buckets",
  "s3.newBucket": "New bucket",
  "s3.bucketsUnread": "Couldn't read some buckets",
  "s3.noBuckets": "No buckets yet",
  "s3.objects": (n: number) => plural(n, "object", "objects"),
  "s3.noUsage": "Not counted yet",
  "s3.planBucket": (bucket: string, store: string) => `Create bucket ${bucket} in ${store}`,
  "s3.deleteBucket": (bucket: string) => `Delete bucket ${bucket}`,
  "s3.deletesFiles": (bucket: string) => `The files in ${bucket} are deleted with it.`,
  "s3.keepsFiles": (bucket: string) =>
    `Only the bucket's record in Kubernetes is deleted. The files in ${bucket} stay in object storage.`,
  "s3.keys": "Access keys",
  "s3.newKey": "New access key",
  "s3.keysEmpty":
    "Only the key that services use, which reaches every bucket. Make a key for a tool that needs only some buckets.",
  "s3.keyAccess.none": "No access",
  "s3.keyAccess.read": "Read only",
  "s3.keyAccess.readWrite": "Read and write",
  "s3.keyAccessOf": (bucket: string) => `Access to ${bucket}`,
  "s3.keyCustom": "Access set outside Zeabur OSS",
  "s3.keyApplying": "Access not applied yet",
  "s3.keyYaml": "View YAML",
  "s3.keyShow": "View key",
  "s3.keyHide": "Hide key",
  "s3.revoke": "Revoke key",
  "s3.revokeKey": (name: string) => `Revoke key ${name}`,
  "s3.keyShared": (name: string) =>
    `${name} has the same key, so deleting this one won't revoke it.`,
  "s3.key.retained":
    "This key is set to keep working after it is deleted, so it can't be revoked here.",
  "s3.usersUnread":
    "The project's service list didn't load. Refresh to see which services use this store.",
  "s3.key.unread":
    "The project's object storage settings didn't load, so this key can't be revoked yet. Revoking a key in use would cut services off. Refresh to try again.",
  "s3.revokeOthers": (kinds: string) =>
    `This also deletes objects of the same name made outside Zeabur OSS: ${kinds}.`,
  "s3.revokeNote": (name: string) =>
    `${name} stops working at once. Apps that use it lose access until you give them a new key.`,
  "s3.planKey": (key: string, store: string) => `Create access key ${key} in ${store}`,
  "s3.field.keyName": "Name",
  "s3.keyNameHint": (store: string) =>
    `Lowercase letters, digits, and hyphens. The key is named ${store}-<name>.`,
  "s3.keyBuckets": "Buckets it can use",
  "s3.keyAccessHint":
    "Read only lists and downloads files. Read and write also uploads and deletes them.",
  "s3.keyNoBucketsYet": "This store has no buckets yet. Create a bucket first.",
  "s3.key.empty": "Give it a name.",
  "s3.key.invalid":
    "Use lowercase letters, digits, and hyphens, and start and end with a letter or digit. The store's name, a hyphen, and the key name can take up to 63 characters together.",
  "s3.key.reserved":
    "The name app is reserved for the key created for services. Pick another name.",
  "s3.key.taken": "This store already has a key of this name.",
  "s3.key.noBuckets": "Give it access to at least one bucket.",
  "add.composeKept.roleObjectStorage": (image: string) =>
    `Runs ${image} as it is: you don't have permission to create object storage in this project.`,
  "db.host": "Host",
  "db.port": "Port",
  "db.database": "Database",
  "db.username": "Username",
  "db.password": "Password",
  "db.noPassword": "No password",
  "db.noPasswordHint": "Any program in the cluster can read and write its data.",
  "db.credentials": "Username and password",
  "db.credentialsIn": (operator: string) => `Set where ${operator} is configured`,
  "db.managed": "Management",
  "db.managedBy": (operator: string) => `Managed by ${operator}`,
  "db.managedHint": "Change the replicas, resources, and disk in the YAML.",
  "db.editYaml": "Edit YAML",
  "db.singleReplica": "One replica. While it is down, the database is unavailable.",
  "db.usesNow": (amount: string) => `Uses ${amount} now.`,
  "db.memoryBelowUse": (used: string) => `It uses ${used} now. Set the maximum higher than that.`,
  "db.uri": "Connection string",
  "db.reveal": "Reveal",
  "db.hide": "Hide",
  "db.inSecret": (secret: string) => `In secret ${secret}`,
  "db.revealFailed": "Couldn't read the secret.",
  "db.command.describe": "View with kubectl",
  "db.command.shell": "Open a shell with kubectl",
  "dbBackups.scheduleUnknown": "Open backup settings to see when the next backup is due.",
  "dbBackups.restorableTo": (at: string) => `Restorable to ${at}`,
  "dbBackups.unknown": "Backup status unavailable",
  "dbBackups.first": "Waiting for the first backup",
  "dbBackups.nothing": "No backup to restore",
  "dbBackups.next": (at: string) => `Next backup ${at}`,
  "dbBackups.scheduled": "Backups run on schedule",
  "dbBackups.missedSince": (name: string, at: string) =>
    `Schedule ${name} has missed every run since ${at}`,
  "dbBackups.failing": "Backups are failing. Data written since then isn't backed up",
  "dbBackups.failingNone": "Backups are failing. The data isn't backed up",
  "dbBackups.stalled": "A backup is stuck, and no new backup can start until it ends or is removed",
  "dbBackups.unscheduled": "No schedule is active. New data isn't backed up",
  "dbBackups.off": "Backups are off. Data written since then isn't backed up",
  "dbBackups.offNone": "Data that is lost or deleted by mistake can't be recovered.",
  "dbBackups.partlyRead": "Only readable restore points are shown. Reload to try again.",
  "dbBackups.unread": "Reload to get the latest backup records.",
  "dbBackups.start": "Start backups",
  "dbBackups.adjust": "Change settings",
  "dbBackups.check": "Check settings",
  "dbBackups.settingsOf": (name: string) => `Backup settings of ${name}`,
  "dbBackups.place": "Location",
  "dbBackups.noPlace": "Not chosen yet",
  "dbBackups.content": "Contents",
  "dbBackups.all": "All data",
  "dbBackups.allAndLog": "All data, and every change as it happens",
  "dbBackups.keepsAll": "every backup is kept",
  "dbBackups.keepsDays": (days: number | string) =>
    typeof days === "number" ? `kept for ${plural(days, "day", "days")}` : `kept for ${days}`,
  "dbBackups.keepsCount": (count: string) => `keeping the last ${count}`,
  "dbBackups.onlyScheduled": "This database is backed up only on its schedule, not on demand.",
  "dbBackups.records": "Backup history",
  "dbBackups.showAll": (n: number) => `Show all ${n}`,
  "dbBackups.restoreFrom": (at: string) => `Restore the backup of ${at}`,
  "dbBackups.logFailedSince": (at: string) =>
    `Changes haven't reached the storage location since ${at}`,
  "dbBackups.logFailed": "Changes aren't reaching the storage location",
  "dbBackups.runUnread": "Couldn't read this backup record. Reload to try again.",
  "dbBackups.earlier": "This backup is in an earlier storage location.",
  "dbBackups.elsewhere":
    "This backup is in an earlier storage location. Switch back to it to restore the backup.",
  "dbBackups.placeUnknown": "Nothing records where this backup is stored, so it can't be restored.",
  "dbBackups.placeUntilNext":
    "The backup settings changed after this backup. Once the next backup finishes, you can see whether this one can be restored.",
  "dbBackups.outcome.failed": "Backup failed",
  "dbBackups.outcome.partiallyFailed": "Backed up only in part",
  "dbBackups.outcome.running": "Backing up",
  "dbBackups.outcome.unknown": "No result reported. Open the backup for details.",

  "restore.action": "Restore",
  "restore.title": (name: string) => `Restore ${name}`,
  "restore.start": "Start restore",
  "restore.clearAndStart": "Clear and restore",
  "restore.when": "Restore to when",
  "restore.byTime": "Any time",
  "restore.byBackup": "A backup",
  "restore.range": (from: string, to: string) => `Any time from ${from} to ${to}`,
  "restore.rangeUpTo": (to: string) =>
    `Any time up to ${to}. The restore fails if no backup is old enough.`,
  "restore.otherRange": (from: string, to: string) => `Use ${from} to ${to}`,
  "restore.useTime": (at: string) => `Use ${at}`,
  "restore.outside": (from: string, to: string) => `Choose a time from ${from} to ${to}.`,
  "restore.otherRangeUpTo": (to: string) => `Use ${to} or earlier`,
  "restore.outsideUpTo": (to: string) => `Choose ${to} or an earlier time.`,
  "restore.thatTime": "the time of that backup",
  "restore.where": "Restore to where",
  "restore.newDisk": "A new disk",
  "restore.currentDisk": "The current disk",
  "restore.happens": "What happens",
  "restore.understood": (name: string) =>
    `I understand that the files ${name} has now will be deleted`,
  "restore.dataFrom": (at: string) => `Data as of ${at}`,
  "restore.mayLeave": "You can leave this page",
  "restore.hide": "Hide",
  "restore.move": (services: string[]) =>
    services.length === 1 ? `Switch ${services[0]}` : `Switch ${services.length} services`,
  "restore.moveBack": "Switch back to the original data",
  "restore.moved": (services: string, copy: string) => `Now using ${copy}: ${services}`,
  "restore.originalKept": (name: string) =>
    `${name} is kept with the original data. Delete it once you're sure`,
  "restore.stillOriginal": (services: string) => `original data still used by ${services}`,
  "restore.db.denied":
    "Ask a project admin for read access to restore records and events before switching.",
  "restore.db.jobGone": "MariaDB's restore record is gone, so there is no result to show.",
  "restore.db.create": (name: string, when: string) =>
    `${name} is created with the data as of ${when}`,
  "restore.db.earlierKeys": (name: string) =>
    `This backup is in an earlier storage location and is read with the current keys. The restore fails if they don't have access. ${name} isn't affected.`,
  "restore.db.unchanged": (name: string) =>
    `${name} keeps running, and the restore doesn't change its data`,
  "restore.db.check": "After a successful restore, switch services to the new database",
  "restore.db.missing":
    "Data written after that time isn't in the new database, and its backups start turned off.",
  "restore.db.primaryChanged": (at: string) =>
    `The primary replica changed at ${at}, so that period can't be restored. Choose a time before or after it.`,
  "restore.db.scheduleChanged": (at: string) =>
    `The backup settings changed at ${at}, so that period can't be restored. Choose a time before or after it.`,
  "restore.db.newPlace": (at: string) =>
    `Backups moved to another storage location after ${at}. The time until the next backup can't be restored. Choose a time before or after it.`,
  "restore.db.noEarlierBackup": (name: string, at: string) =>
    `The storage location has no backup from ${at} or earlier. Delete ${name}, then restore to a later time.`,
  "sentence.database.archiveGap": () => "Some restore times are unavailable",
  "sentence.database.restoreFrom": (p: P) => `After the gap, you can restore from ${p.at} onward.`,
  "sentence.database.restoreAfterBackup": () =>
    "A new backup must finish before you can restore to a later time.",
  "restore.db.open": "Open database",
  "restore.db.creating": (name: string) => `Creating ${name}`,
  "restore.db.failed": (name: string) => `${name} couldn't be restored`,
  "restore.db.done": (name: string) => `${name} is restored`,
  "restore.volume.stop": (service: string) => `${service} stays stopped until you start it`,
  "restore.volume.checkingUse": "Checking whether the disk is in use",
  "restore.volume.inUse": (name: string) => `${name} uses this disk. Stop it before you restore.`,
  "restore.volume.stopTitle": (name: string) => `Stop ${name}`,
  "restore.volume.stopping": (name: string) =>
    `${name} is stopping. You can restore once it has stopped.`,
  "restore.volume.inUseByOther": (name: string) =>
    `${name} is using this disk. You can restore once it no longer does.`,
  "restore.volume.useUnread":
    "Couldn't list everything using this disk. Restore to a new disk instead.",
  "restore.volume.startAfter": (service: string) =>
    `${service} is stopped. Start it when the restore is done`,
  "restore.db.mariaFailed": (name: string) =>
    `The restore ran out of retries. ${name} is unchanged. Restore the backup to a new database.`,
  "restore.db.unknown": (name: string) => `No restore result for ${name}`,
  "restore.db.unknownHint":
    "If you can see your data in the new database, switch the service to it. The original database is kept.",
  "restore.volume.clear": (when: string) =>
    `The current disk is cleared and gets the files as of ${when}.`,
  "restore.volume.create": (name: string, when: string) =>
    `${name} is created with the files as of ${when}`,
  "restore.volume.unchanged": (service: string) =>
    `${service} keeps running, and the restore doesn't change its files`,
  "restore.volume.missing": "Files written after that time aren't on the new disk.",
  "restore.volume.lost":
    "Files added after that time will be deleted, and changes made after that time will be lost.",
  "restore.volume.restoring": (claim: string) => `Restoring ${claim}`,
  "restore.volume.creating": (name: string) => `Creating ${name}`,
  "restore.volume.failed": (name: string) => `Restore to ${name} failed`,
  "restore.place": "Storage location",
  "restore.keys": "Keys",
  "restore.placeNow": "Current storage location",
  "restore.placeBefore": "Earlier storage location",
  "restore.notYet": "can't be restored yet",
  "restore.volume.newHint": (service: string) =>
    `Doesn't affect ${service}, but ${service} can't switch to this disk.`,
  "restore.volume.currentHint": "Clears the files there now. This can't be undone.",
  "restore.volume.currentRunning": (services: string) =>
    `Clears the files there now. This can't be undone. Stop ${services} first.`,
  "restore.volume.over": "Restore to the current disk",
  "restore.volume.stoppedKeys":
    "Automatic backups are stopped. The restore uses the keys they had.",
  "restore.volume.sourceKept": (claim: string) => `The files on ${claim} don't change`,
  "restore.volume.stopFirst": (service: string) =>
    `${service} can only use its own disk. To restore to that disk, stop ${service} first`,
  "restore.volume.thenSwitch": (service: string) =>
    `Switch ${service} to the new disk after the restore`,
  "restore.volume.thenStart": (service: string) => `When it's done, you start ${service}`,
  "restore.volume.filesFrom": (at: string) => `Files as of ${at}`,
  "restore.volume.done": (name: string) => `${name} is restored`,
  "restore.volume.doneOver": (service: string) => `The disk of ${service} is restored`,
  "restore.volume.onlyOwn": (service: string) =>
    `${service} can only use its own disk. To get these files back, restore to the current disk`,
  "restore.volume.moveBack": "Switch back to the original disk",
  "restore.volume.originalKept": (claim: string) =>
    `The original disk ${claim} is kept until you delete it`,
  "restore.volume.earlier": (count: number, place: string) =>
    count === 1
      ? `1 backup in ${place} can't be restored yet`
      : `${count} backups in ${place} can't be restored yet`,
  "restore.volume.keysGone": (secret: string) =>
    `The secret ${secret} is gone. It held the keys of these backups`,

  "db.backup.unmanaged":
    "MongoDB Controllers for Kubernetes doesn't back up MongoDBCommunity databases. Use mongodump to save a copy.",
  "db.backup.unmanagedTitle": "This database can't be backed up here",
  "db.backup.none": "Not backed up",
  "db.backup.unknown": "Fix the unreadable fields above before editing backup settings.",
  "db.backup.ended.succeeded": "Backup finished",
  "db.backup.ended.partiallyFailed": "Backup finished with errors",
  "db.backup.ended.failed": "Backup failed",
  "db.backup.ended.running": "Backup running",
  "db.backup.ended.unknown": "No result reported for this backup",
  "db.seeBackups": "See backups",
  "db.backupsFailed": "Couldn't read the backups.",
  "db.backup.noRun": "No backup yet",
  "db.backup.setUp": "Set up backups",
  "db.backup.getBucket": "No S3 bucket yet? Get one from Cloudflare R2 or Backblaze B2",
  "githubApp.title": "GitHub App",
  "githubApp.what": "Setting up the GitHub App",
  "githubApp.create": "Create GitHub App",
  "githubApp.field.name": "Name on GitHub",
  "githubApp.field.nameHint": "It must be unique on GitHub.",
  "githubApp.field.webhook": "Webhook URL",
  "githubApp.field.webhookHint":
    "Only if Zeabur Builder's webhook receiver is on. Without it, Zeabur Builder checks GitHub for new commits every minute.",
  "githubApp.problem.name.empty": "Enter a name for the App.",
  "githubApp.problem.name.long": "A name can have up to 34 characters.",
  "githubApp.problem.webhook": "The URL must start with https://.",
  "githubApp.continue": "Continue on GitHub",
  "githubApp.handoff.body":
    "GitHub asks you to confirm the new App, then brings you back once it creates the App.",
  "githubApp.handoff.account": "Account",
  "githubApp.handoff.personal": "Your own account",
  "githubApp.handoff.expired": "This link has expired. Create the App again.",
  "githubApp.install": "Install on GitHub",
  "githubApp.open": "Open on GitHub",
  "githubApp.selection.all": "The App can read every repository of this account",
  "githubApp.selection.selected": "The App can read only the repositories chosen on GitHub",
  "githubApp.missingInstallation": (id: number) => `GitHub no longer lists installation #${id}`,
  "githubApp.revoke": "Revoke access",
  "githubApp.revokeInstallation": (id: number) => `Revoke access to installation #${id}`,
  "githubApp.choose": "Choose projects",
  "githubApp.plan.save": "Save the GitHub App",
  "githubApp.plan.secret":
    "Saves the App's keys, which Zeabur Builder reads the repositories with.",
  "githubApp.plan.grants": "Updates which projects Zeabur Builder lets use the installation.",
  "githubApp.plan.project": (project: string) =>
    `Updates the repositories ${project} can pick from.`,
  "githubApp.plan.keysHidden": "The private key goes into a secret and isn't shown here.",
  "githubApp.warning.replacesApp":
    "This replaces the cluster's current GitHub App. Services built with the old App stop picking up new commits until you open the new App to their projects.",
  "githubApp.warning.noWebhook":
    "Without a webhook, Zeabur Builder checks GitHub for new commits every minute.",
  "githubApp.warning.wasEveryNamespace":
    "Every project could use this account before. After this, only the projects you chose can.",
  "githubApp.warning.removesNamespaces":
    "Projects you unchecked can no longer build from this account's repositories.",
  "githubApp.callback.missing": "GitHub sent back incomplete information. Create the App again.",
  "githubApp.return.body": (project: string) =>
    `When GitHub is set up, go back to ${project} and pick a repository in Deploy from Git.`,
  "githubApp.return.action": "Back to Deploy from Git",
  "s3d.what": "storage locations",
  "s3d.unread": "Couldn't load saved storage locations.",
  "s3d.title": "Storage locations",
  "s3d.save": "Save storage location",
  "s3d.plan.copy": (name: string, namespace: string) =>
    `Update copied keys ${name} in ${namespace}`,
  "s3d.plan.keptDenied": (copies: string) =>
    `You don't have permission to change ${copies}, so the old keys stay there. Ask a cluster administrator to enter the new keys in this storage location again and save.`,
  "s3d.plan.keptUnknown": (copies: string) =>
    `${copies} don't name their keys, so they keep the old keys.`,
  "s3d.plan.unsearched":
    "You don't have permission to list secrets in every namespace, so the old keys stay in use wherever these keys were copied.",
  "s3d.add": "Add storage location",
  "s3d.edit": (name: string) => `Edit storage location ${name}`,
  "s3d.plan.save": (name: string) => `Save storage location ${name}`,
  "s3d.plan.remove": (name: string) => `Remove storage location ${name}`,
  "s3d.problem.taken": "This name is taken.",
  "s3d.current": (name: string) => `Current location (${name})`,
  "s3d.details": "Location details",
  "s3d.pick": "Storage location",
  "s3d.manual": "Enter manually",
  "s3d.copied": (name: string) =>
    `When you apply, the keys of ${name} are copied here. When you replace the keys of ${name} later, the review shows which copies change with it.`,
  "s3d.denied": (namespace: string) =>
    `You don't have permission to read secrets in ${namespace}, so you can't copy the storage location's keys. Enter them yourself.`,
  "s3d.from": (name: string) => `Keys copied from ${name}`,
  "s3d.none":
    "Buckets in the cluster's storage locations can be picked here, without typing their keys.",
  "db.backup.endpoint": "Endpoint",
  "db.backup.bucket": "Bucket",
  "db.backup.path": "Folder",
  "db.backup.pathHint": "The database's name when left empty.",
  "db.backup.region": "Region",
  "db.backup.regionHint": "Only if your storage service asks for one.",
  "db.backup.accessKey": "Access key ID",
  "db.backup.secretKey": "Secret access key",
  "db.backup.frequency": "Schedule",
  "backupTime.everyDay": "Every day",
  "backupTime.everyWeek": "Every week",
  "backupTime.daily": (time: string) => `Every day at ${time}`,
  "backupTime.weekly": (day: number, time: string) => `Every ${weekdayEn(day)} at ${time}`,
  "backupTime.utc": (day: number | undefined, time: string) =>
    `${day === undefined ? "" : `${weekdayName("en", day)} `}${time} UTC`,
  "backupTime.both": (words: string, utc: string) => `${words} (${utc})`,
  "backupTime.inUtc": (words: string) => `${words} (UTC)`,
  "backupTime.hint": (zone: string, utc: string, clocksChange: boolean) =>
    `In your browser's time zone, ${zone}. That is ${utc}.${clocksChange ? " When daylight saving time starts or ends, backups run an hour later or earlier." : ""}`,
  "db.backup.keep": "Keep, in days",
  "db.backup.problem.endpoint": "An http:// or https:// address.",
  "db.backup.problem.bucket": "A bucket name: lowercase letters, digits, dots, and hyphens.",
  "db.backup.problem.keys": "Both keys are needed.",
  "db.backup.problem.keep": "From 1 to 365 days.",
  "db.backup.plan": (name: string) => `Back up ${name}`,
  "db.backup.said": (name: string, when: string, where: string) =>
    `Back up ${name} to ${where}, ${when.charAt(0).toLowerCase()}${when.slice(1)}.`,
  "db.backup.saidKeep": (days: number) => `Each backup is kept for ${plural(days, "day", "days")}.`,
  "db.backup.saidKeys": (secret: string) => `The access keys are saved as secret ${secret}.`,
  "db.backup.saidRestart": (name: string) => `${name} restarts to start backing up.`,
  "db.backup.saidNow": (name: string, where: string) => `Back up ${name} to ${where} now.`,
  "db.backup.now": "Back up now",
  "db.backup.starting": "Ready once the database restarts with backups",
  "db.backup.archiveHint":
    "The storage's own error isn't shown here. Check the bucket name and the keys first.",
  "db.backup.planNow": (name: string) => `Back up ${name} now`,
  "db.backup.schedule": "Schedule",
  "db.backup.unscheduled": "No schedule",
  "db.backup.stalled": "Stalled",
  "db.backup.unfinished": (ago: string) => `The backup started ${ago} hasn't finished`,
  "db.backup.failedAgo": (ago: string) => `The backup ${ago} failed`,
  "db.backup.stalledNote":
    "This backup has run for over an hour. The next one waits until it ends or you remove it.",
  "db.backup.remove": "Remove",
  "db.backup.removeTitle": (name: string) => `Remove backup ${name}`,
  "db.backup.saidRemove": (name: string) =>
    `Removes the record of backup ${name}, and the next backup can start. Files already in the backup storage stay.`,
  "db.backup.pluginMissing":
    "This cluster can't back up PostgreSQL yet. An administrator can install what it needs.",
  "db.backup.keepsEverything":
    "Every backup is kept. Set a lifecycle rule on the bucket to delete old ones.",
  "db.backup.fixedFolder": (folder: string) => `The backups always go to ${folder} in the bucket.`,
  "db.backup.change": "Change backups",
  "db.backup.turnOff": "Turn off backups",
  "db.backup.planEdit": (name: string) => `Change backups of ${name}`,
  "db.backup.planOff": (name: string) => `Turn off backups of ${name}`,
  "db.backup.keepKeys": (secret: string) =>
    `Leave both empty to keep the keys in secret ${secret}.`,
  "db.backup.keepRegion": "Leave empty to keep the one saved with the keys.",
  "db.backup.saidNewKeys": (secret: string) => `Replace the access keys in secret ${secret}.`,
  "db.backup.saidCopyKeys": (secret: string, destination: string) =>
    `Replace the access keys in secret ${secret} with the keys of ${destination}.`,
  "db.backup.moved": (where: string) => `Earlier backups stay at ${where}.`,
  "db.backup.movedKeys":
    "You can restore from them without switching back, as long as the current keys can read them.",
  "db.backup.movedCleanup": "MariaDB stops deleting old backups there until you switch back.",
  "db.backup.movedList":
    "Earlier backups leave the list within about half an hour. To restore from them, switch back to the old location and back up once, then choose a time.",
  "db.backup.movedPitr":
    "You can restore to a point in time from the new location after the next scheduled backup finishes. This change doesn't start a backup.",
  "db.backup.saidOff": (name: string, where: string) => `Stop backing up ${name} to ${where}.`,
  "db.backup.saidOffKept": (secret: string) =>
    `The keys stay in secret ${secret}, and backups already in the bucket stay there.`,
  "db.backup.saidOffRestart": (name: string) => `Turning off backups will restart ${name}.`,
  "db.restore.name": "New database name",
  "db.restore.instant": (local: string, utc: string) =>
    `The new database holds the data as of ${local}, which is ${utc} UTC, not what was written after it.`,
  "db.restore.plan": (from: string, name: string) =>
    `Restore ${from} to a new database named ${name}`,
  "db.restore.again": (name: string) => `Restore the backup into ${name} again`,
  "db.restore.againAction": "Restore again",
  "db.restore.againFrom": (name: string, at?: string) =>
    `${at ? `The backup from ${at}` : "The same backup"} is restored into ${name} again.`,
  "db.restore.againReplaces": (name: string) =>
    `Restoring replaces the backed-up collections in ${name}. Changes to those collections since the failed restore will be lost.`,
  "db.restore.copiedSecret": (from: string, into: string) =>
    `The new database gets its own secret ${into} with values copied from ${from}. It keeps using that secret if the original database is deleted.`,
  "db.restored.incomplete": "Keep services off this database until the restore succeeds.",
  "db.restored.check": (name: string) => `Check that your app works with ${name}.`,
  "db.restored.remove": (name: string) => `When you no longer need ${name}, delete it.`,
  "db.restored.open": (name: string) => `Open ${name}`,
  "db.restored.from": (name: string, time: string) => `Restored from ${name}'s backup of ${time}`,
  "db.restored.point": "Switch services to this database",
  "db.restored.pointTitle": (name: string) => `Switch services to ${name}`,
  "db.restored.keep": (name: string) =>
    `${name} keeps running and is kept. Delete it when you no longer need it.`,
  "db.restored.readers": (name: string, services: string) =>
    `Services that can be switched from ${name}: ${services}.`,
  "db.restored.noReaders": (name: string, here: string) =>
    `No service that uses ${name} was found. If you have one, change its connection to ${here}.`,
  "db.restored.readersUnknown": (name: string) =>
    `Couldn't read which services use ${name}. Services that still connect to it stop working when you delete it.`,
  "db.restored.waiting": (name: string) => `Once ${name} is ready, you can switch services to it.`,

  // Usage and history
  "usage.history": "History",
  "usage.live": "Live",
  "usage.liveHint":
    "Approximate values from metrics-server, measured about every 15 seconds. Memory is the working set, the figure the kubelet acts on. The tick marks what each replica reserves (its request); the bar ends at its maximum (its limit) and is hatched when there is none.",
  "usage.cores": (n: string) => (n === "1" ? "1 core" : `${n} cores`),
  "usage.usedWord": (v: string) => `${v} used`,
  "usage.reservedWord": (v: string) => `${v} reserved`,
  "usage.maxWord": (v: string) => `max ${v}`,
  "usage.noMax": "no maximum",
  "usage.noReserved": "nothing reserved",
  "usage.acrossPods": (n: number) => `of ${n} replicas`,
  "usage.ofMax": (pct: string) => `${pct} of max`,
  "usage.together": (n: number) => `${n} replicas combined`,
  "usage.shareOfMax": (pct: string, v: string) => `${pct} of max ${v}`,
  "usage.maxEach": (v: string) => `max ${v} per replica`,
  "usage.reservedEach": (v: string) => `${v} reserved per replica`,
  "usage.sampledOf": (a: number, b: number) => `${a}/${b} replicas measured`,
  "usage.replica": "Replica",
  "usage.notes": "Notes",
  "usage.outOfMemoryOne": (pod: string) =>
    `${pod} last stopped because it went over its memory maximum. Raise the maximum if this happens again.`,
  "usage.outOfMemoryMany": (n: number) =>
    `${n} replicas last stopped because they went over their memory maximum. Raise the maximum if this happens again.`,
  "usage.nearMax": (pod: string, pct: string) =>
    `${pod} uses ${pct} of its memory maximum. If it goes over, the replica is restarted.`,
  "usage.changeMax": "Change the maximum",
  "usage.label": "Usage",
  "usage.why.not-installed": "Metrics Server isn't installed",
  "usage.why.failed": "Couldn't read usage",
  "usage.why.refused": "You don't have permission to view usage",
  "usage.whatMetricsServer":
    "Once it is installed, this page shows how much CPU and memory each replica uses.",
  "usage.stillRuns": "Metrics Server didn't respond. Your services keep running.",
  "usage.installMetricsServer": "Install Metrics Server",
  "usage.askInstall": "A cluster administrator can install it.",
  "usage.askLook": "Ask a cluster administrator to check it.",
  "usage.eachReplica": (n: number) =>
    n === 1 ? "Set for the replica" : `Set for each of the ${n} replicas`,
  "usage.install": "Install",
  "usage.whatLive": "Viewing usage",
  "usage.note.oom": "Out of memory",
  "usage.note.oomHint":
    "Last stopped with OOMKilled: it went over its memory limit and was restarted.",
  "usage.note.oomHintAt": (ago: string) =>
    `Last stopped with OOMKilled ${ago}: it went over its memory limit and was restarted.`,
  "usage.note.overRequest": "Above reserved",
  "usage.note.overRequestHint":
    "Uses more memory than it reserves. When the server runs short of memory, replicas above what they reserve are evicted first.",
  "usage.note.noSample": "No sample yet",
  "usage.note.noSampleHint":
    "metrics-server measures running containers only; a new replica appears within about 30 s.",
  "usage.split": "Show",
  "usage.total": "Total",
  "usage.perReplica": "Per replica",
  "usage.range": "Range",
  "usage.range.1h": "1h",
  "usage.range.6h": "6h",
  "usage.range.24h": "24h",
  "usage.range.7d": "7d",
  "usage.rangeLong.1h": "hour",
  "usage.rangeLong.6h": "6 hours",
  "usage.rangeLong.24h": "24 hours",
  "usage.rangeLong.7d": "7 days",
  "usage.chartLabel": (metric: string, range: string) => `${metric}, last ${range}`,
  "usage.noSampleShort": "No sample",
  "usage.replacedPods": (n: number) =>
    `${plural(n, "replaced replica", "replaced replicas")} (faded)`,
  "usage.markerOom": "Out of memory",
  "usage.markerRestart": "Restart",
  "usage.restartsUnknown": "Restart count unknown",
  "usage.restartsUnknownHint":
    "The metrics store has no restart counts: it doesn't collect kube-state-metrics.",
  "usage.needsStore": "History needs a metrics store.",
  "usage.needsStoreWhat":
    "Then you can see how usage changed over the last 7 days, and when replicas restarted.",
  "usage.installVm": "Install VictoriaMetrics",
  "usage.chooseStore": "Choose another store",
  "usage.needsStoreHint": (service: string) =>
    `Couldn't find ${service}. To let members see project history, set metricsStore.service in Helm to the Service name and port number of Prometheus or VictoriaMetrics.`,
  "usage.whatHistory": "Viewing usage history",
  "usage.proxyHint":
    "Reading this store requires access to metrics for every project. Usually only cluster administrators have this permission.",
  "usage.memberHint":
    "Only members of this project can see its usage history. Ask an administrator to add you to the project.",
  "usage.storeUnavailable": "The metrics store didn't respond.",
  "usage.noSeries": (name: string, range: string) => `No samples for ${name} in the last ${range}.`,
  "usage.noSeriesHint":
    "The metrics store replied without replica samples. Try the last 7 days. If that's empty too, ask a cluster administrator to verify container metrics collection.",
  "usage.source": "History is from",
  "usage.liveSource": "Current values are from metrics-server",
  "usage.stepSeconds": (n: number) => `a point every ${n} s`,
  "usage.stepMinutes": (n: number) => `a point every ${n} min`,
  "usage.tenancy": "Who can see this",
  "usage.tenancyHint":
    "The query only includes replicas in this project. The store itself isn't split by project, so anyone with access can read every project's metrics.",
  "usage.memberTenancyHint": "Project viewers and developers can see metrics for this project.",
  "usage.requests": "Requests",
  "usage.errorRate": "Error rate",
  "usage.latency": "Response time",
  "usage.times": (n: string) => n,
  "usage.perMinute": (n: string) => `${n} per minute on average`,
  "usage.requestsLine": "Requests per minute",
  "usage.serverErrors": (n: string) => `5xx responses: ${n}`,
  "usage.errorLine": "Share of 5xx",
  "usage.p95Note": "95% of requests finished within this time.",
  "usage.p95": "95% within",
  "usage.p50": "Half within",
  "usage.requestsSource":
    "Requests are from Traefik's access log: only those through a domain, about 2 minutes late",
  "usage.needsRequestMetrics": "Requests, error rate, and response time need Request metrics.",
  "usage.needsRequestMetricsWhat":
    "Counting starts once it is installed. Earlier requests aren't added.",
  "usage.installRequestMetrics": "Install Request metrics",
  "usage.requestsDenied": "You don’t have permission to view request statistics in this project.",
  "usage.requestsUnreadable": "Couldn't read request statistics.",
  "usage.requestsSoon": "No requests have been counted yet.",
  "usage.requestsSoonWhat":
    "The first numbers appear within 5 minutes of installing Request metrics. If they don't, install the component again to update its rules.",
  "usage.requestsAsk":
    "Counting requests needs the Request metrics component. Ask a cluster administrator whether it is installed.",
  "usage.rangeEnds": (time: string) =>
    `The 7-day chart updates every 30 minutes and currently ends at ${time}. Choose a shorter range to see newer data.`,
  "usage.viewComponent": "View component",
  "usage.openRequests": "View these requests",
  "usage.noDomain": "This service has no domain, so there are no requests to count.",
  "usage.noDomainWhat":
    "Only requests through a domain are counted, not connections from other services in the cluster.",
  "usage.setDomain": "Set up a domain",
  "usage.noRequests": (range: string) => `No requests in the last ${range}.`,
  "usage.noRequestsWhat": "Choose a longer range to see earlier ones.",
  "usage.requestsStopped": (time: string) => `Requests haven't been counted since ${time}.`,
  "usage.requestsStoppedWhat":
    "Check whether Request metrics and VictoriaLogs are running. CPU and memory come from another source and aren't affected.",
  "usage.loadingChart": "Loading chart…",

  // The cluster's settings
  "clusterSettings.local":
    "Zeabur OSS is running on your computer, so it can't save a cluster name.",
  "clusterSettings.readOnly": "Only a cluster administrator can rename this cluster.",
  "clusterSettings.unread": "Couldn't read this setting. Try again later.",
  "clusterSettings.unreadRights":
    "You don't have permission to view this setting. Ask a cluster administrator.",
  "clusterSettings.view": "View",
  "clusterSettings.name.seen": "Everyone sees this name",
  "clusterSettings.name.hint":
    "Only changes the name Zeabur OSS shows. The name in your kubectl config stays.",
  "clusterSettings.addresses": "Addresses and HTTPS",
  "clusterSettings.host": "Addresses of new services",
  "clusterSettings.host.now": (domain: string, more: number) =>
    `Such as web-shop.${domain}${more > 0 ? `, and ${more} more ${more === 1 ? "domain" : "domains"}` : ""}`,
  "clusterSettings.host.generated": (domain: string) =>
    `Such as web-shop.${domain}, with no DNS to set up`,
  "clusterSettings.host.none":
    "No domain is set, so you have to enter the full address when creating a service.",
  "clusterSettings.host.off": (domain: string) =>
    `Addresses under ${domain} don't work because the domain doesn't point to this cluster.`,
  "clusterSettings.host.moved": (domain: string) =>
    `The server has a new IP address, so addresses under ${domain} don't work`,
  "clusterSettings.host.unknown": (domain: string) =>
    `Couldn't look up where ${domain} points. Its DNS record needs to point to the cluster's entry IP.`,
  "clusterSettings.host.useOwn": "Use your own domain",
  "clusterSettings.host.own": "Your own domain",
  "clusterSettings.host.ownHint": "Needs one DNS record",
  "clusterSettings.host.auto": "A generated address",
  "clusterSettings.host.autoHint": (domain: string) =>
    `Such as web-shop.${domain}. Needs no DNS, good for trying things out.`,
  "clusterSettings.host.existing": "Existing services keep their addresses",
  "clusterSettings.host.domain": "Domain",
  "clusterSettings.host.example": (domain: string) =>
    `New services get addresses such as web-shop.${domain}`,
  "clusterSettings.host.invalid": "Enter a whole domain, such as apps.example.com.",
  "clusterSettings.host.another": "Add another domain",
  "clusterSettings.host.record": "Add this record at your DNS provider",
  "clusterSettings.host.pointing": "DNS record that points here",
  "clusterSettings.host.afterSave":
    "Whether the domain points to this cluster is checked after you save.",
  "clusterSettings.https": "HTTPS certificates",
  "clusterSettings.https.by": (issuer: string) => `Issued and renewed by ${issuer}`,
  "clusterSettings.https.choose": "Pick an issuer when you add a domain",
  "clusterSettings.https.none": "No issuer yet, so new addresses get no certificate",
  "clusterSettings.https.off": (issuer: string) => `${issuer} can't issue certificates right now`,
  "clusterSettings.https.notInstalled":
    "cert-manager isn't installed, so new addresses get no certificate",
  "clusterSettings.address": "Public address of the cluster",
  "clusterSettings.address.found": (list: string) => `${list}, found automatically`,
  "clusterSettings.address.own": (list: string) => `${list}, set by hand`,
  "clusterSettings.address.none": "Couldn't find it, so the DNS record a domain needs is unknown.",
  "clusterSettings.address.note": "The DNS steps use the new address.",
  "clusterSettings.address.useFound": "Find it automatically",
  "clusterSettings.address.foundNow": (list: string) => `${list} now`,
  "clusterSettings.address.useFoundHint": "Uses the address the cluster reports",
  "clusterSettings.address.useOwn": "Set it by hand",
  "clusterSettings.address.useOwnHint": "When a CDN, a load balancer, or a router is in front",
  "clusterSettings.address.field": "IP address or domain",
  "clusterSettings.address.fieldHint": "The record type on the right follows the address.",
  "clusterSettings.address.value": (n: number) => `Address ${n}`,
  "clusterSettings.address.type": (n: number) => `Record type of address ${n}`,
  "clusterSettings.address.another": "Add another address",
  "clusterSettings.github": "Deploy from GitHub",
  "clusterSettings.github.none": "GitHub isn't connected",
  "clusterSettings.github.noneHint":
    "Once connected, people pick a repository and every push deploys.",
  "clusterSettings.github.connect": "Connect GitHub",
  "clusterSettings.github.add": "Add a GitHub account",
  "clusterSettings.github.whose": "Account to connect",
  "clusterSettings.github.own": "Your own account",
  "clusterSettings.github.organization": "An organization",
  "clusterSettings.github.organizationHint": "Needs an owner of the organization",
  "clusterSettings.github.organizationName": "Organization name on GitHub",
  "clusterSettings.github.makes": (name: string) =>
    `A GitHub App named ${name} will be created for use by this cluster only.`,
  "clusterSettings.github.more": "App name and webhook",
  "clusterSettings.github.back": "GitHub brings you back here",
  "clusterSettings.github.app": "GitHub App",
  "clusterSettings.github.pushes": "Deploys right after a push",
  "clusterSettings.github.polls": "Checks for new commits every minute",
  "clusterSettings.github.nowhere": "The App isn't installed on any account yet",
  "clusterSettings.github.nowhereHint": "Install it on the accounts that hold your repositories.",
  "clusterSettings.github.projects": (list: string) => `${list} can use it`,
  "clusterSettings.github.everyProject": "Every project can use it",
  "clusterSettings.github.noProject": "No project can use it yet",
  "clusterSettings.github.saveOnce": (list: string) =>
    `Check the list and save once so ${list} can use it`,
  "clusterSettings.github.unsaved": "Can use it after you save",
  "clusterSettings.github.recreated":
    "Deleted and created again. Check it to let it use the account",
  "clusterSettings.github.gone": "Deleted. It leaves the list when you save",
  "clusterSettings.github.updateBuilder": "Update Zeabur Builder first",
  "clusterSettings.github.updateBuilderHint": (needed: string) =>
    `Choosing projects needs version ${needed} or later`,
  "clusterSettings.github.updateFirst": "Update Zeabur Builder first",
  "clusterSettings.github.components": "Open Components",
  "clusterSettings.github.who": (account: string) => `Who can use ${account}`,
  "clusterSettings.github.grantHint":
    "Members of the projects you check can deploy the repositories the App can read on this account.",
  "clusterSettings.github.repos": "Choose repositories on GitHub",
  "aiBuilder.title": "Write Dockerfiles with AI",
  "aiBuilder.none": "AI isn't set up yet",
  "aiBuilder.noneHint":
    "For a repository without a Dockerfile, AI can read the code and write one to build with.",
  "aiBuilder.keysLeft": (projects: string) => `The previous API key is still in ${projects}`,
  "aiBuilder.setUp": "Set up AI",
  "aiBuilder.edit": "Edit AI settings",
  "aiBuilder.replaceKey": "Replace the key",
  "aiBuilder.changeModel": "Change the model",
  "aiBuilder.remove": "Remove AI settings",
  "aiBuilder.canUse": (model: string, n: number) =>
    `${model}, ${plural(n, "project", "projects")} can use it`,
  "aiBuilder.noProject": (model: string) => `${model}, no project can use it yet`,
  "aiBuilder.unchecked": (model: string) => `${model}. Couldn't check which projects can use it.`,
  "aiBuilder.managed": (model: string, tool: string) =>
    `${model}, managed by ${tool}. Change it there.`,
  "aiBuilder.identityNow": (model: string) => `${model}, signs in with workload identity`,
  "aiBuilder.secretNow": (model: string, secret: string) =>
    `${model}, uses the key in the secret ${secret}`,
  "aiBuilder.refusedNow": (projects: string, ago: string) =>
    `Refused the key of ${projects} ${ago}. AI can't write Dockerfiles there.`,
  "aiBuilder.removing": "Being removed",
  "aiBuilder.otherShape": "Set up in YAML in a way that can't be shown here",
  "aiBuilder.provider": "Provider",
  "aiBuilder.anyProvider": "the model provider",
  "aiBuilder.key": "API key",
  "aiBuilder.createKey": (provider: string) => `Create a key at ${provider}`,
  "aiBuilder.pasteKey": "Paste the key",
  "aiBuilder.keepKey": "Leave empty to keep the current key",
  "aiBuilder.keyLater":
    "The key isn't checked now. The first build with AI shows whether it works.",
  "aiBuilder.keyForNew": (projects: string) =>
    `The key is kept only in the projects. Enter it again to add ${projects}, and every checked project gets it.`,
  "aiBuilder.keyForOther":
    "Another provider or address needs its own key. Every checked project gets it.",
  "aiBuilder.keyRefused": (provider: string, projects: string, ago: string) =>
    `${provider} refused the key of ${projects} ${ago}. Every checked project gets the new key.`,
  "aiBuilder.model": "Model",
  "aiBuilder.modelUnknown": (provider: string, model: string) =>
    `${provider} has no model named ${model}. Check the name.`,
  "aiBuilder.modelUnknownNow": (model: string, ago: string) =>
    `Has no model named ${model}. A build failed because of it ${ago}.`,
  "aiBuilder.modelNames": (provider: string) => `Model names at ${provider}`,
  "aiBuilder.projects": "Projects that can use it",
  "aiBuilder.projectCount": (total: number, checked: number) =>
    `${checked} of ${plural(total, "project", "projects")} checked`,
  "aiBuilder.added": "Added",
  "aiBuilder.dropped": "The key is deleted. Dockerfiles already written stay in use.",
  "aiBuilder.projectsHint":
    "Developers in these projects use the key's quota and can read the key. Create a separate key with a spending limit, and replace it when somebody leaves.",
  "aiBuilder.sends": (provider: string) => `The code goes to ${provider} when you build with AI.`,
  "aiBuilder.address": "API address",
  "aiBuilder.addressHint": "Only for a connection through a proxy or gateway.",
  "aiBuilder.addressBad":
    "Enter an http:// or https:// address without a user name, password, ? or #.",
  "aiBuilder.providerFixed": "Choose “Use an API key” to change it.",
  "aiBuilder.signIn": "Sign-in",
  "aiBuilder.identity": "Workload identity",
  "aiBuilder.secretKey": (secret: string) => `The key in the secret ${secret}`,
  "aiBuilder.identityHint": "Set in YAML. Saving here doesn't change it.",
  "aiBuilder.useKey": "Use an API key",
  "aiBuilder.plan.model": (provider: string, model: string) =>
    `AI writes Dockerfiles with ${model} from ${provider}.`,
  "aiBuilder.plan.enable": (projects: string) => `${projects} can use AI.`,
  "aiBuilder.plan.replace": (projects: string) => `New key for ${projects}.`,
  "aiBuilder.plan.disable": (projects: string) =>
    `${projects} can no longer use AI, and the key there is deleted. Dockerfiles already written stay in use.`,
  "aiBuilder.plan.cleanUp": (projects: string) => `Unused keys in ${projects} are deleted.`,
  "aiBuilder.staging": "Couldn't save the key in every checked project.",
  "aiBuilder.before": "The settings from before stay in use.",
  "aiBuilder.keysKept": "The keys in the projects were kept.",
  "aiBuilder.inProject": (project: string, what: string) => `${project}: ${what}`,
  "aiBuilder.unconfirmed": "Couldn't confirm all the changes. Check the projects below.",
  "aiBuilder.leftover": (secret: string) => `Couldn't delete ${secret}.`,
  "aiBuilder.unusedKey": "Still has an unused key.",
  "aiBuilder.stillOff": "Can't use AI yet.",
  "aiBuilder.stillOn": "Can still use AI.",
  "aiBuilder.checkAgain": "Check again",
  "aiBuilder.issue.cantRead":
    "Can't check whether this project has the key or service account the builder needs.",
  "aiBuilder.issue.forbidden": "You don't have permission to make this change.",
  "aiBuilder.issue.changed": "The settings changed. Review them again.",
  "aiBuilder.issue.invalidSettings":
    "Zeabur Builder refused these settings. Check them, and update Zeabur Builder if it's older than 0.4.",
  "aiBuilder.issue.removing": "The AI settings are being removed. Try again later.",
  "aiBuilder.issue.removalPending":
    "The AI settings are still there. Try removing them again later.",
  "aiBuilder.issue.writeFailed": "Couldn't save this change. Try again.",
  "aiBuilder.issue.unknown": "Can't tell whether the change was saved. Check again.",
  "aiBuilder.remove.services": (n: number) =>
    `${plural(n, "service built", "services built")} with AI can't be updated until you choose another build method or set up AI again.`,
  "aiBuilder.remove.noServices": "No service is built with AI.",
  "aiBuilder.remove.unread": (projects: string) => `Couldn't check the services in ${projects}.`,
  "aiBuilder.remove.deleted": "Deleted",
  "aiBuilder.remove.affected": "Affected",
  "aiBuilder.remove.kept": "Kept",
  "aiBuilder.remove.settings": (provider: string) => `Settings for ${provider}`,
  "aiBuilder.remove.keys": (projects: string) => `And the keys in ${projects}`,
  "aiBuilder.remove.onlyKeys": (projects: string) => `The keys in ${projects}`,
  "aiBuilder.remove.where": (project: string) => `In ${project}, can't build new versions for now`,
  "aiBuilder.remove.running": "Running services",
  "aiBuilder.remove.runningHint": "Keep their current version and don't restart",
  "aiBuilder.offHere": (project: string) => `${project} can't use AI yet.`,
  "aiBuilder.offAsk": (project: string) =>
    `${project} can't use AI yet. An administrator can turn it on.`,
  "aiBuilder.planFailed.on":
    "Railpack can't tell how to build this code. Let AI write a Dockerfile, or add one yourself.",
  "aiBuilder.planFailed.setUp": (project: string) =>
    `Railpack can't tell how to build this code. Let ${project} use AI to write a Dockerfile, or add one yourself.`,
  "aiBuilder.planFailed.ask": (project: string) =>
    `Railpack can't tell how to build this code. Add a Dockerfile yourself, or ask an administrator to let ${project} use AI.`,
  "aiBuilder.write.title": (service: string) => `Let AI write the Dockerfile for ${service}`,
  "aiBuilder.write.reads": (provider: string, service: string) =>
    `${provider} reads the code of ${service} and writes a Dockerfile, which is then built.`,
  "aiBuilder.write.once":
    "Once it works, later builds use the same Dockerfile, and pushing code doesn't use AI again.",
  "aiBuilder.write.action": "Build with AI",
  "aiBuilder.refused.why": (provider: string, project: string) =>
    `${provider} refused the key of ${project}, so AI couldn't write a Dockerfile.`,
  "aiBuilder.refused.ask": "An administrator can replace the key.",
  "aiBuilder.refused.replaced": "The key has been replaced since. Build again.",
  "aiBuilder.modelUnknown.why": (provider: string) =>
    `${provider} doesn't have the model in the AI settings, so AI couldn't write a Dockerfile.`,
  "aiBuilder.modelUnknown.ask": "An administrator can change the model.",
  "aiBuilder.modelUnknown.changed": "The model has been changed since. Build again.",
  "clusterSettings.notify": "Notify when the cluster has a problem",
  "clusterSettings.signIn": "Sign-in",
  "clusterSettings.admins": "How administrators are protected",
  "clusterSettings.admins.single": "Same as everyone: signed out after 1 hour without use",
  "clusterSettings.admins.multiple": "Signed out after 15 minutes without use",
  "clusterSettings.admins.keys": "Security keys only, signed out after 15 minutes without use",
  "clusterSettings.admins.passkey": (idle: string) =>
    `Passkeys only, signed out after ${idle} without use`,
  "clusterSettings.admins.any": (idle: string) =>
    `Admins can sign in with only a password, and are signed out after ${idle} without use`,
  "clusterSettings.byHand.any": "Set by hand: a password alone is enough",
  "clusterSettings.byHand.passkey": "Set by hand: passkeys only",
  "clusterSettings.byHand.stays": "Stays like this unless you turn on security keys only",
  "clusterSettings.admins.when": "Applies from the next sign-in",
  "clusterSettings.idle": "Sign out after this long without use",
  "clusterSettings.idle.hint": "15 minutes suits a cluster that several teams share.",
  "clusterSettings.idle.fixed": "Always 15 minutes with security keys only",
  "clusterSettings.keysOnly": "Security keys only",
  "clusterSettings.keysOnly.hint":
    "Administrators sign in with a passkey that isn't synced to other devices.",
  "clusterSettings.noKey": "You have no security key yet",
  "clusterSettings.noKey.why": "Add one first, or you can't sign in as an administrator again",
  "clusterSettings.noKey.add": "Add",
  "clusterSettings.kubectl": "Address for kubectl",
  "clusterSettings.kubectl.none": "Not set, so people fill it in themselves",
  "clusterSettings.kubectl.field": "Kubernetes API address",
  "clusterSettings.kubectl.hint": "kubectl on people's own computers connects to this address.",
  "clusterSettings.kubectl.invalid": "Enter an address that starts with https://.",
  "clusterSettings.store": "Source of the usage history",
  "clusterSettings.store.default": "VictoriaMetrics in this cluster",
  "clusterSettings.store.notInstalled": "Not installed yet, so no history is kept",
  "clusterSettings.store.missing": (service: string) => `Couldn't find ${service}`,
  "clusterSettings.store.failed": (service: string) => `${service} doesn't respond`,
  "clusterSettings.store.useOwn": "Your own Prometheus or VictoriaMetrics",
  "clusterSettings.store.useOwnHint": "When you already have monitoring",
  "clusterSettings.store.service": "Service address",
  "clusterSettings.store.serviceHint": "Its Kubernetes Service, written as namespace/name:port",
  "clusterSettings.store.tenancy":
    "Only people who can read your store directly can see history. They can see usage for every project.",
  "settings.clusterName": "Cluster name",
  "settings.clusterNameLabel": "Name",
  "settings.clusterNameReset": "Use the default name",
  "settings.storeDefault": "Default",
  "settings.storeSaved": "Saved",
  "settings.teams.single": "1 hour",
  "settings.teams.multiple": "15 minutes",
  // Account and members (Zeabur Identity)
  "account.username": "Username",
  "account.backup":
    "Add a backup passkey on your phone, so losing one device doesn't lock you out.",
  "account.yours": "your account",
  "account.title": "Account",
  "account.kubernetes": "What Kubernetes sees",
  "account.groups": "Groups",
  "account.access": "Projects you can use",
  "account.clusterAdmin":
    "You're a cluster administrator and can change everything in this cluster.",
  "account.unlisted": "Couldn't list the projects, so your access isn't shown.",
  "account.noProjects": "You can't use any project yet.",
  "account.unread": "Access unknown",
  "account.unreadHint": "Couldn't read what you can do here. Reload the page to try again.",
  "account.askAdmin": "To use another project or do more, ask a cluster administrator.",
  "account.allProjects": "All projects",
  "account.filter": "Filter projects",
  "account.role.admin": "Admin",
  "account.role.developer": "Developer",
  "account.role.viewer": "Viewer",
  "gate.askProject": (action: string) =>
    `You don't have permission to ${action} here. Ask a project admin.`,
  "gate.askCluster": (action: string) =>
    `You don't have permission to ${action}. Ask a cluster administrator.`,
  "gate.action.deploy": "deploy services",
  "gate.action.deployFromGit": "deploy from Git",
  "gate.action.build": "start builds",
  "gate.action.changeServices": "change services",
  "gate.action.deleteServices": "delete services",
  "gate.action.scale": "change replicas",
  "gate.action.readSecrets": "see secret values",
  "gate.action.changeSecrets": "change secrets",
  "gate.action.changeConfig": "change config files",
  "gate.action.changeDomains": "change domains",
  "gate.action.createServices": "add Kubernetes Services",
  "gate.action.changeStorage": "change disks",
  "gate.action.changeDatabases": "change databases",
  "gate.action.changeObjectStorage": "change object storage",
  "gate.action.backUpDatabases": "back up databases",
  "gate.action.backUpVolumes": "back up disks",
  "gate.action.restoreVolumes": "restore disks",
  "gate.action.openTerminal": "open a terminal",
  "gate.action.portForward": "forward ports",
  "gate.action.changeNetworkPolicies": "change NetworkPolicies",
  "gate.action.changeObject": "change this object",
  "gate.action.deleteObject": "delete this object",
  "gate.action.changeMembers": "manage members",
  "gate.action.changeApiTokens": "manage API tokens",
  "gate.action.changeNodes": "change server settings",
  "gate.action.deleteNodes": "remove servers",
  "gate.action.changeBackups": "change backups",
  "gate.action.restoreBackups": "restore from backups",
  "gate.action.changeNotifications": "change notifications",
  "gate.action.testNotifications": "send test notifications",
  "gate.action.changeS3Destinations": "change S3 storage locations",
  "gate.action.changeBuildLimits": "change build limits",
  "account.means.admin": "Everything a Developer can, and gives others access.",
  "account.signIn": "Sign-in methods",
  "account.manageSignIn": "Manage sign-in methods",
  "account.addWay": "Add a way to sign in",
  "account.twoWays": "Set up at least two, so that losing one device doesn't lock you out.",
  "account.onlyWay": (way: string) => `Only ${way}. If you lose it, you can't sign in.`,
  "account.password": "password",
  "passkey.unnamed": "Passkey",
  "passkey.added": (date: string) => `Added ${date}`,
  "passkey.lastUsed": "Last used",
  "passkey.remove": "Remove",
  "passkey.removed": "Passkey removed",
  "passkey.lastKept": "Your only passkey can't be removed. Add another first.",
  "passkey.removeTitle": (name: string) => `Remove ${name}?`,
  "passkey.removeOwn": (name: string) =>
    `You can no longer sign in with ${name}. Your other passkeys keep working.`,
  "passkey.removeOther": (name: string, member: string) =>
    `${member} can no longer sign in with ${name}.`,
  "members.sessionsEnd":
    "Sessions that last used this sign-in method end now. Apps may still have access for up to 10 minutes.",
  "passkey.removeAction": "Remove passkey",
  "linked.kind": "Linked account",
  "linked.remove": "Unlink",
  "linked.removed": "Account unlinked",
  "linked.removeTitle": (provider: string) => `Unlink ${provider}?`,
  "linked.removeOwn": (provider: string) =>
    `You can no longer sign in with this ${provider} account. Your passkeys keep working.`,
  "linked.removeOther": (member: string, provider: string) =>
    `${member} can no longer sign in with this ${provider} account.`,
  "link.copy": "Copy link",
  "link.done": "Done",
  "link.expires": (when: string) => `Works once, until ${when}.`,
  "link.notCopied": "You haven't copied the link yet. It isn't shown again after you close this.",
  "link.closeAnyway": "Close anyway",
  "link.send": (name: string) => `${name} opens the link and sets up a way to sign in.`,
  "link.title": (name: string) => `Link for ${name}`,
  "link.anyone": (name: string) =>
    `Anyone who has the link can sign in as ${name}. Send it only to them.`,
  "members.title": "Members",
  "members.tabs": "Pages of Members",
  "members.everyone": "the members",
  "members.invite": "Invite member",
  "members.denied":
    "You don't have permission to invite or change members. Ask a cluster administrator.",
  "members.filter": "Filter members",
  "members.none": "No one can sign in yet",
  "members.noMatch": (query: string) => `No members match “${query}”`,
  "members.you": "(you)",
  "members.role.admin": "Admin account",
  "members.role.member": "Member",
  "members.adminHint":
    "Full control of the cluster and every project. Signs in with a passkey, or a password and a code.",
  "members.disabled": "Disabled",
  "members.disabledHint": "This account is disabled, so it can't sign in or use a link.",
  "members.column.name": "Name",
  "members.column.rights": "Access",
  "members.column.lastSignIn": "Last sign-in",
  "members.password": "Password",
  "members.passwordWithCode": "Password and authenticator code",
  "members.signIn": "Sign-in",
  "members.notSetUp": "Sign-in not set up",
  "members.noLink": "No working link",
  "members.linkExpires": (when: string) => `Link expires ${when}`,
  "members.needsLink": (name: string) => `${name} can't sign in yet and has no working link`,
  "members.noAccount": "No account with this name",
  "members.onlyOne": "Only one way to sign in",
  "members.onlyOneHint": "There's only one way to sign in now. Losing it locks them out.",
  "members.edit": "Edit",
  "members.view": "View",
  "members.addDevice": "Add a device",
  "members.addDeviceHint": "Create a link to set up sign-in on another device.",
  "members.lost": "Device lost or stolen",
  "members.lostHint": "Removes every way to sign in above and ends all sessions.",
  "members.newLink": "New setup link",
  "members.newLinkSend": "Create a link and send it to them, so they can set up sign-in.",
  "members.newLinkEnds": "The earlier link stops working.",
  "members.remove": "Remove member",
  "members.pending": "Setup links",
  "members.pendingLink": "Link not used yet",
  "members.expires": (when: string) => `Expires ${when}`,
  "members.revoke": "Revoke",
  "members.revoked": "Link revoked",
  "members.notInstalled": "Zeabur Identity isn't installed",
  "members.notInstalledBody":
    "A cluster administrator needs to install Zeabur Identity before you can invite people.",
  "members.noIssuer":
    "Can't make setup links without the Zeabur Identity address. Start Zeabur OSS with --issuer-url.",
  "members.notRedeemed":
    "Zeabur Identity doesn't accept setup links yet: they work once it runs with --invitations.",
  "invite.title": "Invite a member",
  "invite.username": "Username",
  "invite.usernameHint": "Lower-case letters, digits, - and . only. It can't be changed later.",
  "invite.invalid": "Use lowercase letters, digits, - and . only, at most 63 characters.",
  "invite.taken": (user: string) => `${user} is already a member.`,
  "invite.displayName": "Display name",
  "invite.optional": "(optional)",
  "invite.admin": "Admin account",
  "invite.create": "Create link",
  "invite.action": (name: string) => `Invite ${name}`,
  "members.plan.adds": (name: string) => `Adds ${name} as a member.`,
  "members.plan.project": (title: string, namespace: string) => `${title} (${namespace})`,
  "members.plan.gets": (name: string, roles: string) => `${name} gets ${roles}.`,
  "members.plan.raised": (name: string, projects: string) => `${name} can now change ${projects}.`,
  "members.plan.noProjects": (name: string) =>
    `${name} can sign in, but can't use any project yet.`,
  "members.plan.link":
    "Makes a setup link that works for 7 days. It's shown once, after you confirm.",
  "members.plan.nothing": "Nothing changes.",
  "members.plan.creates": (n: number) => `${n} new`,
  "members.plan.changes": (n: number) => `${n} changed`,
  "members.plan.deletes": (n: number) => `${n} deleted`,
  "members.plan.changed": "Changed",
  "members.plan.in": (namespace: string) => `in ${namespace}`,
  "members.plan.notShown": "Its contents aren't shown.",
  "roles.legend": "Access",
  "roles.projects": "Chosen projects",
  "roles.projectsHint": "Can use only the projects chosen below.",
  "roles.developer": "Developer",
  "roles.viewer": "Viewer",
  "roles.developerHint":
    "Deploys, changes variables, reads logs and secret values, and opens terminals.",
  "roles.viewerHint": "Sees status and events only, not logs or secret values.",
  "roles.filter": "Filter projects",
  "roles.noProjects": "There are no projects yet.",
  "roles.noMatch": "No projects match.",
  "roles.showOthers": (n: number) =>
    `Also show ${plural(n, "namespace that isn't a project", "namespaces that aren't projects")}`,
  "roles.noneChosen": "No project chosen: they can sign in, but can't use any project.",
  "roles.roleIn": (project: string) => `Role in ${project}`,
  "roles.none": "No projects",
  "roles.noAccess": "No access",
  "roles.unread": "Couldn't read project roles",
  "roles.ownKept": "Only another admin can change your access.",
  "roles.in": (role: string, projects: string) => `${role} in ${projects}`,
  "roles.inCount": (role: string, n: number) => `${role} in ${plural(n, "project", "projects")}`,
  "roles.change": "Change access",
  "roles.title": (name: string) => `Access for ${name}`,
  "roles.save": "Save access",
  "roles.saved": (name: string) => `Saved access for ${name}`,
  "roles.losesAdmin": (name: string) =>
    `${name} becomes a regular account and immediately loses full access to the cluster.`,
  "roles.losesProjects": (name: string, projects: string) =>
    `${name} loses access to ${projects} now.`,
  "roles.losesChanges": (name: string, projects: string) =>
    `${name} can no longer change ${projects}.`,
  "roles.openTerminals": "Open terminal sessions keep working until they end.",
  "roles.becomesAdmin": (name: string) =>
    `${name} becomes an admin account with full control of the cluster, including all projects, servers, and members. After that, ${name} can't sign in using only a password, GitHub or Google.`,
  "reset.title": (name: string) => `Reset sign-in for ${name}?`,
  "reset.consequence": (name: string, parts: string) =>
    `${name} loses ${parts} now. Until someone opens the new link, nobody can sign in as ${name}.`,
  "reset.passkeys": (n: number) => `${n} ${n === 1 ? "passkey" : "passkeys"}`,
  "reset.linked": (n: number) => `${n} linked ${n === 1 ? "account" : "accounts"}`,
  "reset.password": "the password",
  "reset.sessions": (n: number) => `${n} ${n === 1 ? "session" : "sessions"}`,
  "reset.action": "Reset sign-in",
  "reset.link": (name: string) => `You then get a new setup link to send to ${name}.`,
  "reset.tokens": "A device that is signed in now can keep working for up to 10 minutes.",
  "remove.title": (name: string) => `Remove ${name}?`,
  "remove.consequence": (name: string) =>
    `${name} can no longer sign in: their passkeys, linked accounts, password, sessions, and setup links are removed.`,
  "remove.stays": "Their projects and services stay.",
  "remove.bindings": (user: string) =>
    `Projects and services stay. Role bindings for ${user} that other tools or people made also stay.`,
  "remove.action": (name: string) => `Remove ${name}`,
  "remove.done": (name: string) => `Removed ${name}`,
  "sentence.account.lastPasskey": () => "This is your only passkey",
  "sentence.account.lastPasskey.fix": () => "Add another passkey first, then remove this one.",
  "sentence.apiTokens.taken": () => "There is already an API token with that name",
  "sentence.apiTokens.noProjectRoles": () => "Member roles weren't enabled at installation",
  "sentence.apiTokens.noProjectRoles.fix": () => "Install the chart with memberRoles.enabled=true.",
  "sentence.apps.usedByZeabur": () =>
    "Zeabur needs this app to sign people in, so you can't change it here",
  "sentence.apps.usedByZeabur.fix": () => "Change it with the values of the Zeabur OSS chart.",
  "sentence.apps.otherAudiences": () =>
    "This app also gets tokens for other services, so you can't change its cluster access here",
  "sentence.apps.otherAudiences.fix": () =>
    "Change spec.audiences of its OAuthClient, then the app's own settings.",
  "sentence.apps.address.wildcard": () => "An address can't contain *. Enter each one in full.",
  "sentence.apps.address.https": () =>
    "Start the address with https://. http:// works only for 127.0.0.1 and [::1].",
  "sentence.apps.address.written": (p: P) => `Write this address as ${p.address}`,
  "sentence.apps.address.invalid": () =>
    "Enter a complete address, such as https://app.example.com/callback.",
  "sentence.apps.homeUrl": () => "Enter a complete address that starts with https://.",
  "sentence.members.resetSelf": () => "You can't reset your own account",
  "sentence.members.resetSelf.fix": () =>
    "Add a passkey from your account instead, or ask another admin.",
  "sentence.members.removeSelf": () => "You can't remove yourself",
  "sentence.members.removeSelf.fix": () => "Ask another admin to remove you.",
  "sentence.members.notAllRead": (p: P) =>
    `Couldn't read everything ${p.name} can sign in with, so nothing was removed`,
  "sentence.members.olderLink": (p: P) =>
    `The new link for ${p.name} was created, but an older one may still work`,
  "sentence.members.olderLink.fix": () => "Create a new link. That ends the older ones.",
  "sentence.members.usernameTaken": (p: P) => `${p.object} already has the username ${p.name}`,
  "sentence.members.usernameTaken.fix": (p: P) => `Choose another username, or invite ${p.object}.`,
  "sentence.members.noIssuer": () => "Zeabur Identity's address isn't set",
  "sentence.members.noIssuer.fix": () => "Start Zeabur OSS with --issuer-url.",
  "sentence.members.demoteSelf": () => "You can't take away your own administrator access",
  "sentence.members.demoteSelf.fix": () => "Ask another admin to change your access.",
  "sentence.settings.signIn.noDeviceBound": () =>
    "You have no device-bound passkey, so you wouldn't be able to sign in after this change.",
  "sentence.settings.signIn.noDeviceBound.fix": () =>
    "Add a passkey kept on a security key or this device, then try again.",
  "sentence.members.noProjectRoles": () => "Member roles weren't enabled at installation",
  "sentence.members.noProjectRoles.fix": () =>
    "Install the chart with memberRoles.enabled=true, or make the member an admin.",
  "sentence.members.notInstalled": () => "Zeabur Identity isn't installed",
  "sentence.members.notInstalled.fix": () =>
    "Install Zeabur Identity. If it's installed, start Zeabur OSS with the namespace it runs in.",
  // Account and members end
  // Sentences the server names by key (problems; diagnoses, gaps and traces are spread in
  // above); `writeSentence` finds them under `sentence.<key>`.
  "sentence.problem.forbidden.fix.askForRule": (p: P) =>
    `Ask a cluster administrator for ${p.rule}, for example with a ClusterRole granting it and a ClusterRoleBinding to you.`,
  "sentence.problem.forbidden.fix.sendGrant": () =>
    "Send this to an admin. It grants only that permission, and only in this project.",
  "sentence.problem.conflict.fix.olderCrd": () =>
    "Upgrade the CRD where it was installed, then review the changes again.",
  "sentence.problem.conflict.fix.storedVersionDropped": () =>
    "Migrate the objects to a version that stays, remove the old version from the CRD's status.storedVersions, then review the changes again.",
  "sentence.problem.conflict.fix.inUse": () => "Delete them first, then remove it again.",
  "sentence.problem.conflict.fix.removeFirst": () => "Remove them first, then remove it again.",
  "sentence.problem.conflict.fix.alreadyExists": () =>
    "Use another project, or change the name if you can.",
  "sentence.problem.conflict.fix.waitForContainer": () =>
    "Wait until it runs; its logs and events say why it doesn't.",
  "sentence.problem.summary.toolsDisabled": () => "An administrator turned off kubectl terminals.",
  "sentence.problem.summary.toolsUnavailable": () =>
    "The cluster didn't answer the permission check, so kubectl terminals can't open yet. Refresh to try again.",
  "sentence.problem.unavailable.fix.containerTerminal": () =>
    "You can still open a terminal in a container.",
  "sentence.problem.unavailable.fix.tryAgainSoon": () => "Try again in a moment.",
  "sentence.problem.logUnavailable.fix.noPreviousRun": () => "Read the current run's log instead.",
  "sentence.problem.logUnavailable.fix.notStarted": () =>
    "Wait for the container to start; the replica's events say what it is waiting for.",
  "sentence.problem.logUnavailable.fix.removed": () =>
    "Wait a moment and refresh. If it stays unavailable, read the current run's log. To keep logs past restarts, send them to a log store.",
  "sentence.problem.quotaExceeded.fix.scale": (p: P) =>
    p.object
      ? `Run fewer replicas of ${p.object}, reserve less for each, or ask an admin to raise the limit ${p.quota}.`
      : `Ask for less, free some of what the project uses, or ask an admin to raise the limit ${p.quota}.`,
  "sentence.problem.policyDenied.fix.change": () =>
    "Change what it names, or ask whoever runs the policy.",
  "sentence.problem.invalid.fix.ephemeralContainers": () =>
    "Ask a cluster administrator to turn on ephemeral containers (on by default since Kubernetes 1.23), or use an image with a shell.",
  "sentence.problem.invalid.fix.componentUnsupported": () =>
    "This cluster can't install it from here. For other ways, see “View and install cluster components” in the docs.",
  "sentence.problem.invalid.fix.componentValue": (p: P) =>
    `Fill in ${p.input}, then check the changes again.`,
  "sentence.problem.invalid.fix.componentElsewhere": () =>
    "Choose a component the catalog offers on this cluster.",
  "sentence.problem.invalid.fix.templateUpgrade": () =>
    "The upgrade would bring back a field you removed, next to the one you set instead. Change it back by hand, then upgrade again.",
  "sentence.problem.conflict.fix.terminalImage": (p: P) =>
    `Ask a cluster administrator to let the servers pull ${p.image}, or to set ${p.setting} in the Zeabur OSS chart to an image the servers can pull.`,
  "sentence.problem.conflict.fix.terminalContainerStart": () =>
    "Read the replica's events for the reason; a policy may forbid the user it runs as.",
  "sentence.problem.badRequest.fix.toolsLocally": () =>
    "Run kubectl and helm in your own terminal.",
  "sentence.problem.summary.edit.changedSince": (p: P) =>
    `${p.field} was changed by someone else after you began to edit.`,
  "sentence.problem.edit.fix.changedSince": () =>
    "Copy what you want to keep, discard your changes, and edit the object again.",
  "sentence.problem.summary.podSecurity.breaksLevel": (p: P) =>
    `${p.name} has ${p.settings} in its YAML, which ${p.profile === "restricted" ? "Strict" : "Compatible"} doesn't allow.`,
  "sentence.problem.summary.podSecurity.reachesHost": (p: P) =>
    `${p.name} has ${p.settings} in its YAML, so it can access the server it runs on. ${p.profile === "restricted" ? "Strict" : "Compatible"} doesn't allow that.`,
  "sentence.problem.podSecurity.fix.editYaml": () => "Change it in the YAML, then try again.",
  "sentence.problem.summary.delete.replaced": (p: P) =>
    `${p.name} was deleted in the meantime, and a new one has its name.`,
  "sentence.problem.delete.fix.replaced": () =>
    "Close this and check the new one before you delete it.",
  "sentence.problem.summary.basicAuth.nameTaken": (p: P) =>
    `${p.kind} ${p.name} already exists and doesn't belong to this Ingress.`,
  "sentence.problem.basicAuth.fix.nameTaken": () =>
    "Use a different Ingress or free up that name first.",
  "sentence.problem.summary.certificate.nameTaken": (p: P) =>
    `Secret ${p.name} already serves another hostname.`,
  "sentence.problem.certificate.fix.nameTaken": (p: P) =>
    `Use a separate Ingress for ${p.hostname}.`,
  "sentence.problem.summary.maintenance.backend": (p: P) =>
    `Can't identify the maintenance Service and port for ${p.hostname}.`,
  "sentence.problem.maintenance.fix.backend": () =>
    "Deploy the Error pages template again, then turn maintenance off. You can also edit the HTTPRoute with kubectl.",
  "sentence.problem.summary.port.shared": (p: P) =>
    `Service ${p.service} also sends traffic to replica ${p.replica}, so its target port can't change.`,
  "sentence.problem.port.fix.shared": () =>
    "Check the Service selector and the replica's labels before changing the port.",
  "sentence.problem.summary.publicPort.mismatch": (p: P) =>
    `Service ${p.service} doesn't select any replicas of ${p.name}.`,
  "sentence.problem.summary.servers.mismatch": () => "Can't apply this exact server choice.",
  "sentence.problem.servers.fix.mismatch": () =>
    "Choose servers by name and select “Wait for one”.",
  "sentence.problem.summary.publicPort.alreadyPublic": (p: P) =>
    `A Service named ${p.name} already exists.`,
  "sentence.problem.publicPort.fix.alreadyPublic": () =>
    "Reload the page: this port may already be open.",
  "sentence.problem.summary.publicPort.otherProtocolOpen": (p: P) =>
    `Port ${p.port} is already open for the other protocol, and has the name that this one needs.`,
  "sentence.problem.publicPort.fix.otherProtocolOpen": (p: P) =>
    `Close port ${p.port} first. Then open both: each gets a name of its own.`,
  "sentence.problem.summary.publicPort.nameTooLong": (p: P) =>
    `${p.name} is longer than the 63 characters a Service name can have.`,
  "sentence.problem.publicPort.fix.nameTooLong": () =>
    "Use a Service with a shorter name, then try again.",
  "sentence.problem.summary.publicPort.unknownPort": (p: P) => `The service has no port ${p.port}.`,
  "sentence.problem.publicPort.fix.unknownPort": () =>
    "Reload the page and pick one of the ports it lists.",
  "sentence.problem.summary.publicPort.noSelector": (p: P) =>
    `Service ${p.service} doesn't pick any replicas, so an open port would lead nowhere.`,
  "sentence.problem.publicPort.fix.noSelector": () =>
    "Use a Service that picks this service's replicas.",
  "sentence.problem.summary.publicPort.portTaken": (p: P) =>
    `Another service in this project already has port ${p.port} open.`,
  "sentence.problem.publicPort.fix.portTaken": () =>
    "Close the port there first, or open a different one.",
  "sentence.problem.summary.publicPort.notPublic": (p: P) =>
    `Port ${p.port} isn't open to the internet.`,
  "sentence.problem.publicPort.fix.notPublic": () => "Reload the page: it may already be closed.",
  "sentence.problem.summary.bad-request": () => "The request isn't valid.",
  "sentence.problem.summary.unauthenticated": () => "The cluster didn't accept your sign-in.",
  "sentence.problem.summary.signed-out": () => "You're signed out.",
  "sentence.problem.summary.forbidden": (p: P) =>
    p.verb
      ? `You don't have permission to ${verbEn[p.verb] ?? p.verb} ${thingEn(p)}.`
      : "You don't have permission.",
  "sentence.problem.summary.not-found": (p: P) =>
    p.name ? `${p.name} doesn't exist.` : "It doesn't exist.",
  "sentence.problem.summary.log-unavailable": () => "Couldn't read this log.",
  "sentence.problem.summary.conflict": (p: P) =>
    p.name
      ? `The request about ${p.name} conflicts with how things are now.`
      : "This conflicts with how things are now.",
  "sentence.problem.summary.componentSettingsChanged": () =>
    "The settings changed while you were editing.",
  "sentence.problem.summary.changed": (p: P) =>
    p.name ? `${p.name} changed after you reviewed it.` : "It changed after you reviewed it.",
  "sentence.problem.summary.replaced": (p: P) =>
    `${p.name} is another object with the same name. The one you reviewed is gone.`,
  "sentence.problem.summary.veleroLocation": () =>
    "Velero's storage location still uses the old settings, and this update would stop your backups. Follow the steps to move it, then update.",
  "sentence.problem.summary.builderAgent": () =>
    "From this version on, you manage the AI builder yourself, so this update would delete it or fail. Follow the steps to keep it, then update.",
  "sentence.problem.summary.backupKey": () => "This backup was made with another backup key",
  "sentence.problem.summary.diskShrinks": (p: P) =>
    `The disk is ${readableSize(p.size)} and can't shrink. Choose that size or a larger one.`,
  "sentence.problem.summary.diskFixed": (p: P) =>
    `The disk is ${readableSize(p.size)}, and the storage class ${p.storageClass} can't make it larger. Keep that size.`,
  "sentence.problem.summary.olderCrd": (p: P) =>
    `${p.component} needs ${p.crd} ${p.needed} or later. The cluster has ${p.found}, installed by another tool.`,
  "sentence.problem.summary.storedVersionDropped": (p: P) =>
    `The new ${p.crd} for ${p.component} no longer supports ${p.versions}. The cluster may still have objects stored in any of those versions.`,
  "sentence.problem.summary.inUse": (p: P) =>
    p.more === "0" ? `${p.users} still use it.` : `${p.users} and ${p.more} more still use it.`,
  "sentence.problem.summary.already-exists": (p: P) =>
    p.objects
      ? `Project ${p.namespace} already contains ${p.objects}.`
      : p.name
        ? `${p.name} already exists.`
        : "It already exists.",
  "sentence.problem.summary.expired": () => "This request has expired.",
  "sentence.problem.summary.managed": (p: P) =>
    p.name ? `Another tool manages ${p.name}.` : "Another tool manages this.",
  "sentence.problem.summary.system-namespace": (p: P) =>
    `${p.name ?? "This name"} is reserved for Kubernetes or Zeabur OSS.`,
  "sentence.problem.summary.invalid": (p: P) =>
    p.name ? `The cluster refused the change to ${p.name}.` : "The cluster refused the change.",
  "sentence.problem.summary.ownedUnsupported": () =>
    "Only workloads, databases, object stores and their access keys support “owned”. Leave it out to delete this object.",
  "sentence.problem.summary.refused": () => "This change wasn't sent to the cluster.",
  "sentence.problem.summary.too-many-requests": () => "The cluster is busy.",
  "sentence.problem.summary.github": (p: P) => `GitHub didn't answer as expected: ${p.detail}`,
  "sentence.problem.conflict.fix.backupKey": () =>
    "Under Cluster → Components, open Velero, enter the earlier key in Backup encryption key, then try again.",
  "sentence.problem.github.fix": () =>
    "Try again. If it keeps failing, check that the cluster can reach GitHub.",
  "sentence.problem.summary.githubApiUrl": () => "The GitHub App's api-url must be an https URL.",
  "sentence.problem.githubApiUrl.fix": () =>
    "Set api-url in the github-app Secret to the https address of GitHub's API.",
  "sentence.problem.summary.githubGrantBuilder": (p: P) =>
    `Choosing projects needs Zeabur Builder ${p.needed ?? ""} or later.`,
  "sentence.problem.githubGrantBuilder.fix": (p: P) =>
    `Update Zeabur Builder to ${p.needed ?? ""} or later in Cluster → Components, then save again.`,
  "sentence.problem.summary.githubGrantGone": (p: P) =>
    `${p.project ?? ""} doesn't exist or is being deleted.`,
  "sentence.problem.githubGrantGone.fix": () =>
    "Open the list again and choose from the projects it shows.",
  "sentence.problem.summary.unavailable": () => "The cluster can't be reached.",
  "sentence.problem.summary.internal": () => "Something went wrong in Zeabur OSS.",
  "sentence.problem.summary.cluster-error": (p: P) =>
    p.name
      ? `The cluster couldn't complete the request about ${p.name}.`
      : "The cluster couldn't complete the request.",
  "sentence.problem.summary.quota-exceeded": (p: P) =>
    p.name
      ? `The change to ${p.name} would go over the project's limit.`
      : "This would go over the project's limit.",
  "sentence.problem.summary.policy-denied": (p: P) =>
    p.name
      ? `A policy in the cluster refused the change to ${p.name}.`
      : "A policy in the cluster refused this.",
  "sentence.problem.why.log-range": () => "Choose a time range of seven days or less.",
  "sentence.problem.why.quota-exceeded": (p: P) =>
    p.resource
      ? `The project's limit ${p.quota} allows ${p.hard} of ${p.resource}, and ${p.used} is already used.`
      : `The project's limit ${p.quota} doesn't leave room for this.`,
  "sentence.problem.why.policy-denied": (p: P) =>
    p.policy ? `The policy ${p.policy} answered:` : "The cluster answered:",
  // Problems the page makes itself
  "sentence.page.noAnswer": () => "Zeabur OSS didn't respond.",
  "sentence.page.status": (p: P) => `The request failed with HTTP ${p.status}.`,
  "sentence.page.reload": () => "Check that Zeabur OSS is still running, then reload the page.",
  "sentence.page.followFailed": () => "Couldn't start live log updates.",
  "sentence.page.followOff": () => "Turn off Live updates to see the cluster's answer.",
  "origin.code": "Errors in the app",
  "origin.configuration": "Settings to change",
  "origin.cluster": "Caused by the cluster",
  "origin.upstream": "Caused outside the cluster",
  "origin.unknown": "Other problems",
  "origin.code.hint": "The app's own code or command stops it; its logs say why.",
  "origin.configuration.hint":
    "A setting of this service causes it: a variable, a limit, a check, or an address.",
  "origin.cluster.hint":
    "The problem comes from the service's cluster: its servers, quotas, or available resources.",
  "origin.upstream.hint": "Something outside the cluster causes it, such as an image registry.",
  "origin.unknown.hint":
    "The cluster reported a status without a cause. Open the problem to see replica events and the last logs.",
  "fixer.clusterAdmin": "Ask a cluster administrator.",
  "fixer.clusterAdmin.lead": "This needs a cluster administrator: ",
  "diagnosis.copy": "Copy diagnosis",
  "diagnosis.copied":
    "Diagnosis copied. Logs are copied as they are, so check them before you paste.",
  "diagnosis.copyFailed": "Couldn't copy the diagnosis. Try again.",
  "wrongPort.use": (port: number) => `Use port ${port}`,
  "wrongPort.plan": (service: string, port: number) => `Use port ${port} for ${service}`,
  "diagnosis.lastSeen": "Last seen",
  "trace.title": "Connection checks",
  "trace.reachable": "Reachable",
  "trace.unreachable": "Not reachable",
  "trace.unverified": "Couldn't confirm that it can be reached",
  "browserCheck.checking": "Checking from your browser…",
  "browserCheck.reachable": "Reachable from your browser",
  "browserCheck.unreachable": "Not reachable from your browser",
  "browserCheck.unreachableHint":
    "The browser doesn't say why. Check the domain's DNS record and its certificate, and whether the service answers.",
  "browserCheck.skipped": "The browser can only check HTTPS addresses without a wildcard.",
  "trace.howToFix": "How to fix",
  "trace.showChecks": "Show connection checks",
  "trace.hop.ok": "Passed",
  "trace.hop.failed": "Failed",
  "trace.hop.unknown": "Not checked",
  "status.uncheckedWhy": "Its containers started, but nothing checks that it answers requests.",
  "status.addTrafficCheck": "Add a traffic check",
  "rollout.ready": (ready: number, desired: number) => `${ready} of ${desired} new replicas ready`,
  "rollout.older": (n: number) =>
    plural(n, "old replica still running", "old replicas still running"),
  "rollout.stuckLine": "Deployment stuck",
  "rollout.waitsLine": "The new release waits on this",
  "trace.waiting": (name: string) => `Waiting for ${name} to be ready`,
  "trace.stopped": (name: string) => `${name} is scaled to 0`,
  "trace.noReplica": "No replica is ready",
  "event.word.restarting": didEn("keeps restarting"),
  "event.word.imagePull": didEn("can't pull its image"),
  "event.word.checkFailed": didEn("fails its health check"),
  "event.word.stopping": didEn("is stopping"),
  "event.word.failed": didEn("failed"),
  "event.word.noServer": didEn("has no server to run on"),
  "event.word.mountFailed": didEn("couldn't set up storage"),
  "event.word.createFailed": didEn("can't create a replica"),
  "event.word.startFailed": didEn("can't start a replica"),
  "event.word.gaveUp": didEn("failed too many times and stopped"),
  "event.word.tookTooLong": didEn("ran out of time"),
  "event.word.evicted": didEn("was moved off its server"),
  "event.word.outOfMemory": didEn("ran out of memory"),
  "event.word.lowMemory": didEn("is low on memory"),
  "event.word.lowDisk": didEn("is low on disk space"),
  "event.word.notReady": didEn("isn't ready"),
  "event.word.ready": didEn("is ready"),
  "event.word.closed": didEn("takes no new replicas"),
  "event.word.open": didEn("takes new replicas again"),
  "event.word.rebooted": didEn("was rebooted"),
  "event.word.notCreated": didEn("couldn't be created"),
  "event.word.created": didEn("was created"),
  "event.word.waitsForReplica": didEn("waits for a replica to use it"),
  "event.word.placed": didEn("was given a server"),
  "event.word.pulling": didEn("is pulling its image"),
  "event.word.pulled": didEn("has its image"),
  "event.word.containerCreated": didEn("created a container"),
  "event.word.containerStarted": didEn("started a container"),
  "event.word.scaling": didEn("is changing its number of replicas"),
  "event.word.replicaCreated": didEn("created a replica"),
  "event.word.replicaRemoved": didEn("removed a replica"),
  "event.word.runStarted": didEn("started a run"),
  "event.word.runRemoved": didEn("removed an old run"),
  "event.word.runEnded": didEn("ended a run"),
  "event.word.completed": didEn("completed"),
  "changes.release": (revision: number) => `Release #${revision}`,
  "common.on": "On",
  "common.off": "Off",
  "draft.fromTo": (what: string, before: string, after: string) => `${what} ${before} → ${after}`,
  "draft.turnOn": (what: string) => `${what}: on`,
  "draft.turnOff": (what: string) => `${what}: off`,
  "draft.scales": (n: number) =>
    `Applying runs ${plural(n, "replica", "replicas")}. Nothing else changes.`,
  "draft.noRestart": "Applying doesn't restart the service.",
  "settings.group.source": "Source and version",
  "settings.group.compute": "Replicas and resources",
  "settings.group.resources": "Resources",
  "settings.group.storage": "Disks and schedules",
  "settings.group.run": "How it runs",
  "settings.group.name": "Name",
  "settings.group.advanced": "Advanced",
  "settings.group.nameAndDelete": "Name and deletion",
  "settings.createdAt": "Created",
  "settings.deleteHint": "A review shows what goes with it before anything is deleted.",
  "yaml.rowHint": "View or edit the Kubernetes configuration",
  "yaml.open": "Open YAML",
  "security.label": "Permissions at run time",
  "security.profile.mixed": "Set in YAML",
  "security.about.mixed": "Its YAML has only some of the settings of Strict.",
  "security.about.breaksStrict": (settings: string) =>
    `Its YAML has ${settings}, which Strict doesn't allow.`,
  "security.about.reachesHost":
    "It can access the server it runs on. To change this, edit its YAML.",
  "images.version": "Version",
  "images.versionHint": "The image tag, such as 1.5.0",
  "images.digestHint": "Pinned to a digest, so it always runs this exact image",
  "images.private": "Private image",
  "images.privateHint":
    "The cluster pulls the image with this login. All containers of the service share it.",
  "images.noLogin": "No login needed",
  "images.logins": (names: string) => `Signs in with ${names}`,
  "images.addLogin": "Add login",
  "images.editLogin": "Edit login",
  "images.removeLogin": "Remove login",
  "form.unlimited": "No limit",
  "form.memoryLimitHint": "For each replica. A replica that goes over it restarts.",
  "form.memoryLimitTask": "A run that goes over it fails.",
  "form.cpuLimitHint": "Work above it is slowed down.",
  "form.reserved": "Reserved resources",
  "form.reservedEach": (amounts: string) => `${amounts} for each replica`,
  "form.reservedNone": "Nothing reserved",
  "form.reservedCpu": (amount: string) => `${amount}`,
  "form.reservedMemory": (amount: string) => `${amount}`,
  "form.reservedHint":
    "The server sets this much aside for each replica, whether it uses it or not.",
  "form.probeOff": "Not set up",
  "form.probeAsks": (how: string, port: string) => `${how} on port ${port}`,
  "form.probeNow": (check: string, every: string, failures: string) =>
    `${check}, every ${every} s, fails after ${failures} in a row`,
  "storage.none": "This service has no disk, so its files are lost when it restarts.",
  "storage.said.removed": (path: string) => `Unmount ${path}`,
  "storage.said.changed": (path: string) => `Disk ${path}`,
  "storage.unmounts": "Unmounts when applied; its files stay",
  "storage.unmount": "Unmount disk",
  "storage.unmountHint":
    "Once the disk is unmounted, the service can't access its files. The disk and its files stay in the project.",
  "buildSource.fromSource": "Build from source",
  "stopBuilding.hint": "The service keeps the image it runs now.",
  "stopBuilding.stop": "Stop building",
  "buildOptions.title": "Build options",
  "buildOptions.directory": (path: string) => `Folder ${path}`,
  "buildOptions.dockerfile": (path: string) => `Dockerfile ${path}`,
  "buildOptions.variables": (n: number) => `${plural(n, "build variable", "build variables")}`,
  "part.variables": "Variables",
  "part.networking": "Networking",
  "part.storage": "Storage",
  "part.display-name": "Display name",
  "form.nameHint":
    "Changes only the name shown here. Domains, addresses, and the Kubernetes name stay the same, and nothing restarts.",
  "confirm.serviceName": (name: string, title: string) =>
    `Show ${name} as ${title}. Its Kubernetes name stays the same.`,
  "confirm.resetServiceName": (name: string) => `Use the default display name for ${name}.`,
  "part.compute": "Compute",
  "buildSource.title": "Source",
  "buildSource.image":
    "The service runs an image now. Build it from Git or from a folder instead, and each new build goes live.",
  "buildSource.git":
    "Zeabur Builder builds this repository. Change the repository or branch, or upload a folder instead.",
  "buildSource.upload":
    "Zeabur Builder builds the folder you upload. Upload a new version, or build from Git instead.",
  "buildSource.changeGit": "Change repository",
  "buildSource.uploadBody": (service: string) =>
    `${service} then runs what Zeabur Builder builds from this folder, and each new build goes live.`,
  "gitSource.tokenAgain":
    "The saved token isn't shown. Type it again to keep reading the repository with a token.",
  "gitSource.open": "Connect Git",
  "gitSource.container": "Container",
  "gitSource.done": "Done",
  "stopBuilding.action": "Stop building from source",
  "stopBuilding.note": (service: string) =>
    `${service} keeps running its current image and stops updating when you push. Images already in the registry stay.`,
  "stopBuilding.noteOthers": (service: string) =>
    `${service} keeps running its current image. Other sources push to the same image repository and can still update this service.`,
  "buildOptions.hint":
    "Where in the repository Zeabur Builder builds from, and the variables only the build can read.",
  "buildOptions.none": "No build variables yet. Add KEY=value lines below.",
  "buildOptions.fromSecret": (secret: string) => `Value in secret ${secret}`,
  "buildOptions.literal": "Value stored directly in build settings",
  "buildOptions.remove": "Remove",
  "buildOptions.add": "Add or replace",
  "buildOptions.addHint": (secret: string) =>
    `KEY=value lines. The values go to secret ${secret}; the build reads them as secrets and doesn't keep them in the image.`,
  "part.build": "Build",
  "part.health-checks": "Health checks",
  "part.security": "Security",
  "group.edit": "Group services",
  "group.hint":
    "The sidebar lists the services of one group together. Drag a service to another group to move it.",
  "group.new": "New group",
  "group.add": "Add",
  "group.name": "Group name",
  "group.placeholder": "e.g. shop",
  "group.empty": "Drag a service here. A group with no services is gone once you save.",
  "group.dragHint":
    "Press Space or Enter to pick up a service, the arrow keys to move it to another group, Space or Enter again to drop it, and Escape to cancel.",
  "group.pickedUp": (service: string) => `Picked up ${service}.`,
  "group.over": (service: string, group: string) => `Drop to move ${service} to ${group}.`,
  "group.notOver": (service: string) => `${service} isn't over a group.`,
  "group.dropped": (service: string, group: string) => `Moved ${service} to ${group}.`,
  "group.stays": (service: string) => `${service} stays where it was.`,
  "group.invalid":
    "Use at most 63 characters: a–z, A–Z, 0–9, -, _ or ., starting and ending with a letter or digit.",
  "part.images": "Container images",
  "images.update": "Update version",
  "images.fix": "Fix image or login",
  "images.unreadable": "Couldn't read the container images or image registry settings.",
  "images.blocked": "Fix the image reference first.",
  "registry.login": "Registry login",
  "registry.new": "New login",
  "registry.add": "Add a login",
  "registry.remove": "Remove this login",
  "images.busy": "Checking this image…",
  "images.ok": "This image can be read.",
  "images.denied":
    "The image registry refused access. Check the login and make sure it can read this image.",
  "images.missing": "Image not found. Check the name and tag.",
  "images.failed":
    "The registry didn't return a result. You can still save. If the name or tag is wrong, the deployment shows a pull error.",
  "part.updates": "Automatic updates",
  "start.title": "Start command",
  "start.own": "The image's own command",
  "start.argsOnly": "The image's start program with these arguments",
  "start.type": "Command type",
  "start.optional": "Leave empty to use the image's own command.",
  "start.type.shell": "Shell command",
  "start.type.program": "Program and arguments",
  "start.about.shell": "Runs in the image's /bin/sh, so $NAME, && and pipes work.",
  "start.about.program": "For an image without a shell, or to change only the arguments.",
  "start.program": "Program",
  "start.programHint": (own?: string) =>
    own
      ? `Leave empty to use the image's start program, ${own}.`
      : "Leave empty to use the image's start program.",
  "start.args": "Arguments",
  "start.argsHint":
    "$(NAME) is replaced by the value of the variable NAME, here and in the program.",
  "start.unclosed": "A quotation mark is missing.",
  "start.useOwn": "Use the image's own command",
  "start.ownRuns": "Runs the image's own command.",
  "part.tasks": "Scheduled tasks",
  "part.schedule": "Schedule",
  "tasks.hint":
    "Run a command from this service on a schedule, such as a nightly cleanup or a report.",
  "tasks.none": "No scheduled tasks yet",
  "tasks.noneHint": "Add one to run a command from this service at set times.",
  "runsOn.title": "Where it runs",
  "runsOn.of": (service: string) => `Where ${service} runs`,
  "runsOn.any": "Can run on any server with room",
  "runsOn.any.later": "Including servers that join later",
  "runsOn.any.with": (servers: string) => `Including ${servers} and servers that join later`,
  "runsOn.any.without": (servers: string) =>
    `Including servers that join later, but not ${servers} (reserved)`,
  "runsOn.only": (servers: string) => `Runs only on ${servers}`,
  "runsOn.only.one": (server: string) => `When ${server} is down, the service stops too`,
  "runsOn.only.many": "When none of them can be used, the service stops until one is back",
  "runsOn.prefer": (servers: string) => `Runs on ${servers} when possible`,
  "runsOn.prefer.why": "Otherwise, it uses another server with room",
  "runsOn.data": (server: string) => `Can run only on ${server}`,
  "runsOn.data.why": (server: string) => `Its data is only on ${server}'s disk`,
  "runsOn.data.unknown": "Couldn't read which server has its data",
  "runsOn.unmatched": "No server matches now",
  "runsOn.unmatched.wait": "New replicas can't start until a server matches",
  "runsOn.unmatched.other": "Until one does, it uses another server with room",
  "runsOn.servers": "Servers it can use",
  "runsOn.labels": "Servers with these labels",
  "runsOn.all": "All servers",
  "runsOn.emptyServers": "Choose at least one server",
  "runsOn.emptyLabels": "Choose at least one label",
  "runsOn.server.data": "Has the data",
  "runsOn.server.noData": "Does not have this service's data",
  "runsOn.server.mismatch": "Labels don't match",
  "runsOn.server.offline": "Not responding",
  "runsOn.server.free": (cpu: string, memory: string) => `${cpu} and ${memory} of memory free`,
  "runsOn.server.reserved": "Reserved for chosen services",
  /** One line: only the first reason starts with a capital. */
  "runsOn.server.about": (reasons: string[]) =>
    reasons.map((r, i) => (i === 0 ? r : r.charAt(0).toLowerCase() + r.slice(1))).join(", "),
  "runsOn.server.here": "Runs here now",
  "runsOn.server.gone": "No longer in the cluster",
  "runsOn.otherwise": "When none of them can be used",
  "runsOn.otherwise.wait": "Wait for one",
  "runsOn.otherwise.useAnother": "Use another server",
  "runsOn.byLabel": "Choose by label",
  "runsOn.byServer": "Choose by server",
  "runsOn.yaml": "View YAML",
  "runsOn.yaml.hide": "Hide YAML",
  "runsOn.custom": "The current rules are set in YAML. Change them there.",
  "runsOn.database.single":
    "This database has one replica, so it is unavailable for a short time while it restarts.",
  "runsOn.forbidden": "You don't have permission to view servers, so you can't change this.",
  "confirm.servers.all": (service: string) => `${service} can run on any server with room.`,
  "confirm.servers.wait": (service: string, servers: string) =>
    `${service} will run only on ${servers}.`,
  "confirm.servers.useAnother": (service: string, servers: string) =>
    `${service} will run on ${servers} when possible.`,
  "confirm.servers.labels": (labels: string) => `servers labeled ${labels}`,
  "scaling.automatic": "Scaling rules control the replica count and can start the service again.",
  "scaling.unread":
    "Couldn't read the scaling rules, so the number of replicas can't be changed now.",
  "scaling.title": "By time of day",
  "scaling.none": "For example, more replicas during office hours",
  "scaling.addHours": "Add hours",
  "scaling.removeHours": (hours: string) => `Remove ${hours}`,
  "scaling.atOtherTimes": (replicas: string) =>
    replicas === "1" ? "1 replica runs at other times" : `${replicas} replicas run at other times`,
  "scaling.stoppedOtherwise": "The service is stopped at other times",
  "scaling.outside": "Replicas outside the hours below",
  "scaling.zeroOutside": "The service stops outside the hours below",
  "scaling.fewest": "The fewest replicas",
  "scaling.zeroIdle": "The service stops while it has no work",
  "scaling.askInstall": "An administrator has to install KEDA first",
  "scaling.askCreate": "Only a cluster administrator can add hours",
  "scaling.installs":
    "KEDA is installed as well. It changes the number of replicas at these hours.",
  "scaling.installAndAdd": "Install and add",
  "scaling.waiting": "You can save the hours once the installation is done.",
  "scaling.days": "Days of the week",
  "scaling.days.daily": "Every day",
  "scaling.days.weekdays": "Monday to Friday",
  "scaling.days.weekend": "Saturday and Sunday",
  "scaling.from": "Start",
  "scaling.to": "End",
  "scaling.toNextDay": "End (next day)",
  "scaling.sameTime": "The end time can't be the same as the start time.",
  "scaling.badReplicas": "Enter a whole number from 1 to 1000.",
  "scaling.overlapping": (most: number) =>
    `These hours overlap others, so up to ${plural(most, "replica runs", "replicas run")}.`,
  "scaling.neverFewer": (most: number) =>
    `${most} replicas run, because the number never drops below that of other times.`,
  "scaling.maximum": "Maximum replicas",
  "scaling.maximumHint": (rule: string) => `${rule}. You can change this condition in YAML.`,
  "scaling.badMaximum": (least: number) => `Enter a whole number from ${least} to 1000.`,
  "scaling.hours": (
    days: string,
    from: string,
    to: string,
    nextDay: boolean,
    replicas: number,
    zone?: string,
  ) =>
    `${days}, ${from} to ${to}${nextDay ? " the next day" : ""}${zone ? ` (${zone})` : ""}, ${plural(replicas, "replica", "replicas")}`,
  "scaling.upTo": (most: string, reasons: string[]) =>
    `Up to ${most} ${most === "1" ? "replica" : "replicas"} ${reasons.join(" or ")}`,
  "scaling.schedule": "at times set in YAML",
  "scaling.cpu": (percent: string) => `when CPU use is above ${percent}% of what is reserved`,
  "scaling.memory": (percent: string) => `when memory use is above ${percent}% of what is reserved`,
  "scaling.events": (source: string) => `when ${source} asks for more`,
  "scaling.range": (least: string, most: string) =>
    least === most ? least : `Changes between ${least} and ${most}`,
  "scaling.removed": "The replica count above then applies at all times",
  "scaling.byQueue": (source: string, least: string, most: string) =>
    `By the queue length in ${source}, ${least} to ${most}`,
  "scaling.stopped":
    "0 for now. The service starts during its scheduled hours or when there's work.",
  "scaling.state.pending": "Not in effect yet",
  "scaling.state.active": "More replicas run now",
  "scaling.state.idle": "The usual number runs now",
  "scaling.state.paused": "Paused in YAML",
  "scaling.failed": (reason: string) => `Not in effect: ${reason}`,
  "tasks.add": "Add scheduled task",
  "tasks.paused": "Paused",
  "tasks.badName": (max: number) =>
    `Use up to ${max} characters: lowercase English letters, digits, and hyphens, starting and ending with a letter or digit.`,
  "tasks.needCommand": "Enter the command to run.",
  "tasks.needSchedule": "Enter when it runs.",
  "tasks.badKeep": "Enter a whole number from 0 to 100.",
  "tasks.planTitle": (name: string, service: string) =>
    `Add scheduled task ${name} from ${service}`,
  "tasks.addTitle": (service: string) => `Add a scheduled task to ${service}`,
  "tasks.addHint": (service: string) =>
    `The task copies the image, variables, and disks of ${service} when you create it, and every run uses that copy. If the image of ${service} changes later, the task keeps the old one.`,
  "tasks.command": "Command",
  "tasks.schedule": "Schedule",
  "tasks.scheduleHint": "Five cron fields: minute, hour, day of month, month, day of week.",
  "tasks.zone": "Time zone",
  "tasks.noZone": "This time zone doesn't exist.",
  "tasks.zoneHint": "Leave empty to use the cluster's default time zone, usually UTC.",
  "tasks.name": "Name",
  "tasks.container": "Container to copy",
  "tasks.overlap": "If the last run is still running",
  "tasks.overlap.forbid": "Skip the new run",
  "tasks.overlap.allow": "Run both",
  "tasks.overlap.replace": "Stop the last run and start the new one",
  "tasks.keepSucceeded": "Successful runs to keep",
  "tasks.keepFailed": "Failed runs to keep",
  "tasks.runs": "Runs",
  "tasks.runTitle": (name: string) => `Run ${name} now`,
  "tasks.runNow": "Run now",
  "tasks.noRuns": "No runs yet. Unless it's paused, the task runs at the next scheduled time.",
  "tasks.run.running": "Running",
  "tasks.run.succeeded": "Succeeded",
  "tasks.run.failed": "Failed",
  "tasks.manual": "Started by hand",
  "tasks.next": "Next run",
  "tasks.last": "Last run",
  "tasks.ended.running": "still running",
  "tasks.ended.succeeded": "succeeded",
  "tasks.ended.failed": "failed",
  "tasks.pause": "Pause schedule",
  "tasks.resume": "Resume schedule",
  "tasks.nextAt": (at: string) => `Next run ${at}`,
  "tasks.nextPaused": "None while it is paused",
  "tasks.nextUnknown": "Unknown",
  "tasks.noneYet": "It hasn't run yet",
  "tasks.lasted": (seconds: number) =>
    seconds < 60 ? `${seconds}s` : `${Math.floor(seconds / 60)}m ${seconds % 60}s`,
  "tasks.see": "See runs",
  "tasks.took": (seconds: number) =>
    seconds < 60 ? `took ${seconds}s` : `took ${Math.floor(seconds / 60)}m ${seconds % 60}s`,
  "tasks.lastRuns": (n: number) => `Last ${n} runs`,
  "tasks.kept": (succeeded: number, failed: number) =>
    `The cluster keeps the last ${succeeded} successful and ${failed} failed runs of this task.`,
  "tasks.allRuns": (n: number) => `Show all ${n} runs`,
  "tasks.pauseTitle": (name: string) => `Pause ${name}`,
  "tasks.resumeTitle": (name: string) => `Resume ${name}`,
  "tasks.settingsHint": "Changes apply from the next run.",
  "tasks.overlapSkips": "A run is still going, and this task is set to skip the new run.",
  "tasks.runsDenied":
    "Run history is unavailable. Ask a project administrator for permission to list jobs.batch and list cronjobs.batch.",
  "tasks.replaceActive": "Running now stops any active run first.",
  "tasks.skipActive": "A new run can't start until the active run finishes.",
  "tasks.runsUnread":
    "Run history didn't load. Refresh and look under Runs for the last run's status.",
  "tasks.replaceStops": (runs: string) =>
    `A run is still going, and this task stops it for a new one: ${runs} stops first.`,
  "confirm.certificateIssuer": (host: string, issuer: string) =>
    `Get the certificate of ${host} from ${issuer}.`,
  "confirm.certificateOwn": (host: string) => `Use your own certificate for ${host}.`,
  "action.useCertificate": "Use certificate",
  "warn.httpOnlyWildcard": (host: string) =>
    `${host} is HTTP only: a wildcard certificate needs an issuer with DNS-01. Ask a cluster administrator to add one, then choose it.`,
  "warn.ownCertificate": (host: string, date: string) =>
    `${host} uses your certificate. It expires on ${date}; replace it before then.`,
  "warn.issuerShared": (route: string, issuer: string, hosts: string) =>
    `${issuer} also signs the certificates of ${hosts}: Ingress ${route} names one issuer for all its domains.`,
  "domainCert.gateway":
    "This domain uses the certificate configured on the cluster's Gateway. Ask a cluster administrator to replace it there.",
  "domainCert.planTitle": (host: string) => `Change the certificate of ${host}`,
  "domainCert.nowNone": "No HTTPS certificate yet.",
  "domainCert.expires": (date: string) => `Expires on ${date}.`,
  "domainCert.fromIssuer": "Get one automatically",
  "domainCert.fromOwn": "Use my own certificate",
  "domainCert.issuer": "Issuer",
  "domainCert.defaultIssuer": (issuer: string) => `Default (${issuer})`,
  "domainCert.needsDns": (issuer: string) =>
    `${issuer} can't sign a wildcard domain: that needs a DNS-01 issuer`,
  "domainCert.ownMoves": (route: string, hosts: string) =>
    `Ingress ${route} asks cert-manager for the certificates of ${hosts} too, so this domain moves to an Ingress of its own.`,
  "domainCert.ownKept": (route: string, hosts: string, first: string) =>
    `Ingress ${route} asks cert-manager for the certificates of ${hosts} too, so this domain has to move to an Ingress of its own. ${first} first.`,
  "domainCert.keptBy.password": (_host: string) => "Remove the password",
  "domainCert.keptBy.redirect": (host: string) => `Stop redirecting ${host}`,
  "domainCert.keptBy.maintenance": (host: string) => `End maintenance on ${host}`,
  "domainCert.certificate": "Certificate (PEM)",
  "domainCert.certificateHint": "The certificate first, then any intermediate certificates.",
  "domainCert.key": "Private key (PEM)",
  "domainCert.keyHint":
    "Paste an unencrypted key. It's stored in a secret and won't be shown again.",
  "domainCert.badCert": "Paste a PEM certificate that starts with -----BEGIN CERTIFICATE-----.",
  "domainCert.badKey":
    "Paste an unencrypted PEM private key starting with -----BEGIN PRIVATE KEY-----, -----BEGIN RSA PRIVATE KEY----- or -----BEGIN EC PRIVATE KEY-----.",
  "domainCert.upload": "Upload file",
  "domainCert.nothing": "The domain already uses this issuer.",
  "domains.default": "Default",
  "domains.suffix": (n: number) => `Domain ${n}`,
  "domains.remove": (name: string) => `Remove ${name}`,
  "domains.reset": "Go back to the install's domains",
  "domains.state.pointsHere": "Points to this cluster",
  "domains.state.sslip": "No DNS setup needed",
  "domains.state.missing": "No record yet",
  "domains.state.elsewhere": "Points elsewhere",
  "domains.state.unknown": "Not confirmed",
  "domains.moved": (from: string, to: string) =>
    `The server's address changed from ${from} to ${to}. This domain still points to ${from}, and so do URLs made under it.`,
  "issuers.noWildcards": "No issuer signs wildcard domains such as *.example.com yet.",
  "issuers.docs": "Add an issuer for wildcard domains",
  "issuers.docsAnchor": "create-an-issuer-for-wildcard-domains",
  "issuers.install": "Install it",
  "issuers.default": "Default",
  "issuers.staging": "Staging",
  "issuers.wildcards": "any address, including every subdomain such as *.example.com",
  "issuers.noWildcard": "single domains such as shop.example.com",
  "domainAccess.planTitle": (host: string) => `Change the redirect for ${host}`,
  "domainAccess.allow": "Only these IP addresses",
  "domainAccess.allowed": "Some IPs only",
  "domainAccess.goes": (host: string) => `When someone opens ${host}`,
  "domainAccess.serve": "Open this service",
  "domainAccess.redirect": "Send visitors to another domain",
  "domainAccess.to": "Send to",
  "domainAccess.toHint": (host: string, to: string) => `${host}/about goes to ${to}/about`,
  "check.title": "Regular check",
  "check.offer": "Know when the domain is down",
  "check.offerBody":
    "Checks run every minute, and you get a notification after 2 minutes without a normal response.",
  "check.askAdmin": (name: string) =>
    `Domain checks require ${name}. Ask a cluster administrator to install it.`,
  "check.password": "The check has no password, so it can't open this domain.",
  "check.range": "Time range",
  "check.range.24h": "24 hours",
  "check.range.7d": "7 days",
  "check.chart": (average: string) => `Response time, ${average} on average`,
  "check.noResponse": "No normal response during this period.",
  "check.noOutage": "No outages recorded during this period.",
  "check.outages": "Outages and gaps in checks",
  "check.down": (start: string, lasted: string) => `${start}, down for ${lasted}`,
  "check.unchecked": (start: string, lasted: string) => `${start}, not checked for ${lasted}`,
  "check.downSince": (start: string) => `${start}, still down`,
  "check.downUntil": (end: string) => `${end}, responding normally again`,
  "check.downWeek": "Down for more than 7 days",
  "check.status": (status: number) => `Responded with ${status}`,
  "check.timeout": "Timed out",
  "check.noAnswer": "No response",
  "check.tells": (list: string) => `Notifies ${list} after 2 minutes without a normal response.`,
  "check.tellsNobody": "Nobody is notified when the domain is down.",
  "check.setNotifications": "Set notifications",
  "domainPage.open": "Open site",
  "domainPage.staged": "Changes to review",
  "domainPage.alsoFor": (hosts: string) => `Also applies to ${hosts}`,
  "domainPage.downFor": (why: string, lasted: string) => `${why}, down for ${lasted}`,
  "domainPage.downWeek": (why: string) => `${why}, down for more than 7 days`,
  "domainPage.address": "Address",
  "domainPage.access": "Who can open it",
  "domainPage.pages": "What visitors see",
  "domainPage.certificate": "HTTPS certificate",
  "domainPage.cert.auto": "Issued and renewed automatically",
  "domainPage.cert.afterDns": "Issued automatically once the DNS records take effect",
  "domainPage.redirect": "Redirect",
  "domainPage.noRedirect": "No redirect, opens this service",
  "domainPage.movedTo": (to: string) => `Redirects permanently to ${to}`,
  "domainPage.sentTo": (to: string) => `Redirects temporarily to ${to}`,
  "domainPage.password": "Password protection",
  "domainPage.needsPassword": "Visitors need a password",
  "domainPage.noPassword": "No password",
  "domainPage.allowed": "Allowed IP addresses",
  "domainPage.everyone": "Everyone",
  "domainPage.errorPage": "Error page",
  "domainPage.noErrorPage": "Visitors see only the error code when the service doesn't respond",
  "domainPage.showsError": (heading: string) =>
    `Shows “${heading}” when the service doesn't respond`,
  "domainPage.showsOwn": "Shows your page when the service doesn't respond",
  "domainPage.maintenance": "Maintenance mode",
  "domainPage.maintenanceFor": "Show visitors a maintenance page while you update the site",
  "domainPage.seesMaintenance": "Visitors see the maintenance page",
  "domainPage.toMaintenance": "Visitors will see the maintenance page",
  "domainPage.toSite": "Visitors will see the site",
  "domainPage.startMaintenance": "Start maintenance",
  "domainPage.endMaintenance": "End maintenance",
  "domainPage.onlyTraefik": "Only available for an Ingress served by Traefik",
  "domainCert.byIssuer": (issuer: string) => `Issued by ${issuer}, and renewed before it expires`,
  "domainCert.renewed": "Renewed before it expires",
  "domainCert.replaceYourself": "Replace it yourself before it expires",
  "domainAccess.redirectFor": "For example, from www to the main domain",
  "domainAccess.temporaryHint": "You can undo it at any time.",
  "domainAccess.passwordFor": "For a test site or an internal tool",
  "domainAccess.passwordStopsCheck": "Regular checks can't access a password-protected domain.",
  "domainAccess.passwordPlan": (name: string) => `Change the password of ${name}`,
  "domainAccess.random": "Generate",
  "domainAccess.allowFor": "For example, the fixed address of your office or VPN",
  "domainAccess.allowPlan": (name: string) => `Change the allowed IP addresses of ${name}`,
  "domainAccess.theList": "the allowed IP addresses",
  "domainAccess.address": (n: number) => `IP address ${n}`,
  "domainAccess.mine": "Your current IP",
  "domainAccess.addAddress": "Add an address",
  "domainAccess.removeAddress": (address: string) => `Remove ${address}`,
  "domainAccess.lockedOut": (mine: string) =>
    `Your current IP ${mine} isn't in the list, so you won't be able to open this domain after you apply the changes.`,
  "domainAccess.addMine": "Add my address",
  "domainPages.ownPage": "Show this page",
  "domainPages.codeOnly": "Show only the error code",
  "domainPages.preview": "Preview",
  "domainPages.heading": "Title",
  "domainPages.line": "Text",
  "domainPages.asHtml": "Edit as HTML",
  "domainPages.asText": "Edit title and text only",
  "domainPages.default.error": "The site is temporarily unavailable",
  "domainAccess.badTo": "Enter a domain, like example.com.",
  "domainAccess.sameTo": "Enter a domain other than this one.",
  "domainAccess.kind": "Redirect type",
  "domainAccess.permanent": "Permanent",
  "domainAccess.temporary": "Temporary",
  "domainAccess.permanentHint":
    "Search engines switch to the new domain and browsers remember it, so visitors may still be redirected after you undo it.",
  "domainAccess.password": "Ask for a password",
  "domainAccess.passwordHint": "It isn't shown again after you save, so keep a copy.",
  "domainAccess.gatewayMoves": (hosts: string) =>
    `A redirect applies to the whole HTTPRoute, so this domain moves to a route of its own. The current route still serves ${hosts}.`,
  "domainAccess.passwordSet": "A password is set.",
  "domainAccess.change": "Change password",
  "domainAccess.username": "Username",
  "domainAccess.newPassword": "Password",
  "domainAccess.badUser": "Enter a username without spaces or colons.",
  "domainAccess.badPassword": "Use at least 8 characters, and at most 72 bytes.",
  "domainAccess.nothing": "Nothing changed.",
  "domainAccess.redirects": "Redirects",
  "domainAccess.protected": "Password protected",
  "domainAccess.theRedirect": "this domain's redirect",
  "domainPages.planTitle": (host: string) => `Change the pages of ${host}`,
  "domainPages.maintenance": "Show the maintenance page",
  "domainPages.maintenanceHint": (service: string) => `${service} keeps running.`,
  "domainPages.errorPagesHint": "Visitors see this page when the service doesn't respond.",
  "domainPages.gatewayMoves": (hosts: string) =>
    `Maintenance applies to the whole HTTPRoute, so this domain moves to a route of its own. The current route still serves ${hosts}.`,
  "domainPages.pagesHint": "Every domain of the project shows the same pages.",
  "domainPages.noServerHint":
    "Applying this also deploys a small nginx instance in the project to serve the page.",
  "domainPages.page": "Page to edit",
  "domainPages.html": "HTML",
  "domainPages.tooLarge": "Each page can be up to 64 KiB.",
  "domainPages.nothing": "Nothing changed.",
  "domainPages.inMaintenance": "Maintenance",
  "domainPages.withErrorPages": "Error pages",
  "domainPages.default.lang": "en",
  "domainPages.default.maintenance": "The site is under maintenance",
  "domainPages.default.later": "We'll be back soon.",
  "domainPages.default.retry": "Refresh the page in a few minutes",
  "ports.about":
    "Clients outside the cluster connect straight to a port, without a domain. For services that don't speak HTTP, such as a database.",
  "ports.open": "Open a port",
  "ports.waiting": (port: number) => `Port ${port} waits for an address from the load balancer.`,
  "ports.waitingNodePort": (port: number) =>
    `Port ${port} is waiting for a load balancer address. Until then, connect to a server address on the port assigned by the cluster. Once the load balancer has an address, use it with port ${port}.`,
  "ports.databaseOpen": "Database port open outside the cluster",
  "ports.close": (port: string) => `Close port ${port}`,
  "ports.closeShort": "Close",
  "ports.closeTitle": (port: string, name: string) => `Close port ${port} of ${name}`,
  "ports.openTitle": (port: string, name: string) => `Open port ${port} of ${name} to the internet`,
  "ports.openTitleShort": (name: string) => `Open a port of ${name}`,
  "ports.databaseTitle": (name: string) =>
    `Opening this port exposes the ${name} database outside the cluster`,
  "ports.databaseBody":
    "Its own password is then all that protects the data, and bots try common passwords on open database ports within minutes. When you can, connect from a service in this project through its private address instead.",
  "ports.anyoneTitle": "Anyone on the internet can connect to this port",
  "ports.anyoneBody":
    "There's no password or HTTPS in front of this port. The service must check who connects.",
  "ports.allOpen": "Every port of this service is already open.",
  "ports.port": "Port",
  "ports.external": "External port",
  "ports.externalHint":
    "Clients on the internet connect to this port. Leave it empty to use the service port.",
  "addr.title": "Private addresses",
  "addr.internet": "Open to the internet",
  "addr.opens": (from: string) => `Opens ${from} to the internet`,
  "addr.project": "Services in this project",
  "addr.cluster": "Services in other projects",
  "addr.node": "On the servers",
  "addr.loadBalancer": "Load balancer",
  "addr.nodePortOnly": (port: number) => `Node port ${port}`,
  "addr.nodeHint":
    "Node ports are from 30000 to 32767 by default. To connect through a server, its firewall must allow the port.",
  "ip.out.only": (list: string) => `Only ${list}, this project, and DNS`,
  "ip.out.none": "Only this project and DNS",
  "ip.edit": "Edit",
  "ip.editOut": (name: string) => `Edit where ${name} can connect`,
  "ip.out.drawer": (name: string) => `Where ${name} can connect`,
  "ip.out.switch": "Only allow connections to these addresses",
  "ip.addresses": "Addresses",
  "ip.out.hint":
    "One IP address or CIDR range per line. Leave it empty to allow only this project and DNS.",
  "ip.in.note":
    "Any other address gets 403. Behind a load balancer or proxy, Traefik may see the proxy's address instead of the visitor's.",
  "ip.out.note":
    "Other services in this project and DNS stay reachable. The limit works only if the cluster's network plugin enforces NetworkPolicy.",
  "ip.bad": (list: string) => `Not an IP address or CIDR range: ${list}.`,
  "ip.needOne": "Enter at least one IP address or CIDR range.",
  "ip.nothing": "Nothing changed.",
  "ip.planOut": (name: string) => `Limit where ${name} can connect`,
  "useShared.open": "Read a config file or secret",
  "useShared.title": (service: string) => `Read a config file or secret in ${service}`,
  "useShared.lead":
    "The service reads the values from the config file or secret you choose. After a value changes, the service reads it on its next restart.",
  "useShared.planTitle": (name: string, service: string) => `Use ${name} in ${service}`,
  "useShared.group": "Config file or secret",
  "useShared.usedBy": (names: string) => `Also read by ${names}.`,
  "useShared.which": "Which variables",
  "useShared.allHint": "Every key becomes a variable, including keys added later.",
  "useShared.one": "One key",
  "useShared.oneHint": "Read one key's value into a variable you name.",
  "useShared.key": "Key",
  "useShared.variable": "Variable name",
  "useShared.badVariable":
    "Use only A–Z, a–z, 0–9, and underscores. Start with a letter or an underscore.",
  "useShared.exists": (name: string) => `The container already has ${name}.`,
  "useShared.already": (container: string) =>
    `${container} already reads all keys from the selected source.`,
  "vars.referenceKept": (source: string) =>
    `${source} stays, with all its keys; only this variable goes.`,
  "useShared.stop": (name: string) => `Stop reading ${name}`,
  "warn.commandUnproven.stopsFirst": (service: string) =>
    `The old replica of ${service} stops before the new one starts. If the command doesn't work, ${service} is down until you change it back.`,
  "warn.commandUnproven.noReadinessProbe": (service: string) =>
    `${service} has no traffic check, so a new replica counts as ready as soon as it starts and the old one stops. If the command doesn't work, ${service} can be down until you change it back.`,
  "warn.taskImageCopied": (service: string, image: string) =>
    `The task uses ${image}, the current image for ${service}. If ${service} changes its image later, the task keeps using the same image.`,
  "warn.domainMoved": (host: string, from: string, to: string) =>
    `${host} moves from ${from} to a route of its own, ${to}.`,
  "warn.routeDeleted": (route: string, host: string) =>
    `${route} routes only ${host}, so it is deleted with it.`,
  "warn.permanentRedirect": (host: string) =>
    `Browsers remember a permanent redirect: if you remove it later, earlier visitors of ${host} still go to the old target until they clear their cache.`,
  "warn.publicDatabase": (name: string) =>
    `${name} is a database, and this opens it to the internet. Make sure it asks for a strong password.`,
  "warn.removesCapabilities": (containers: string) =>
    `Strict removes added capabilities from ${containers}. A program that needs one of them can fail.`,
  "warn.publicPortBlocked": (port: string, policies: string) =>
    `Port ${port} won't answer from the internet: connection rules (${policies}) block it. Allow the sources you need on port ${port} in those rules.`,
  "warn.publicPort": (port: string) =>
    `Port ${port} opens on the servers' addresses. If another program on a server already uses it, the port stays closed.`,
  "warn.passwordOverHttp": (hosts: string) =>
    `Without HTTPS on ${hosts}, the password travels over the network in plain text.`,
  "draft.add": "Add to changes",
  "draft.pendingHere": "has pending changes",
  "draft.replacing": "Replacing replicas…",
  "draft.leaveSafe": "You can leave this page. The rollout will continue.",
  "draft.unread": "Can't read the rollout progress.",
  "draft.progress": "View progress",
  "draft.count": (n: number) => plural(n, "change pending", "changes pending"),
  "draft.variables": (removed: string, added: string, changed: string) =>
    sentenceCase(
      new Intl.ListFormat("en").format(
        [
          removed && `remove ${removed}`,
          changed && `change ${changed}`,
          added && `add ${added}`,
        ].filter(Boolean),
      ),
    ),
  "draft.nextRun": "Takes effect from the next run.",
  "draft.review": "Review changes",
  "draft.leaveTitle": "Leave without saving?",
  "draft.leaveBody": (n: number) =>
    `${plural(n, "change has", "changes have")} not been applied. Leaving discards ${n === 1 ? "it" : "them"}.`,
  "draft.stay": "Stay",
  "draft.leave": "Discard and leave",
  "draft.discard": "Discard",
  "draft.discardAll": "Discard all",
  "draft.title": (name: string) => `Save changes to ${name}`,
  "project.view": "View",
  "project.viewMap": "Map",
  "project.viewList": "List",
  "project.suggestions": (n: number) => plural(n, "suggestion", "suggestions"),

  "project.activity": "Activity",
  "freshness.failed": "Couldn't refresh",
  "freshness.justNow": "Updated just now",
  "freshness.ago": (count: number, unit: "minute" | "hour" | "day") =>
    `Updated ${count}${unit === "minute" ? "m" : unit === "hour" ? "h" : "d"} ago`,
  "freshness.refresh": "Refresh",
  "home.state.fine": (services: number, projects: number) =>
    services === 1
      ? "Your service is running."
      : `All ${services} services in ${plural(projects, "project", "projects")} are running.`,
  "home.state.problems": (problems: number, others: number) => {
    const affected =
      problems === 1 ? "1 problem affects services" : `${problems} problems affect services`
    if (others === 0) return `${affected}.`
    if (problems === 0)
      return others === 1 ? "1 thing needs attention." : `${others} things need attention.`
    return `${affected}, and ${others} other ${others === 1 ? "thing needs" : "things need"} attention.`
  },
  "home.state.rolling": (n: number) =>
    n === 1 ? "1 service is rolling out." : `${n} services are rolling out.`,
  "home.state.unchecked": (n: number) =>
    `Couldn't fully check ${plural(n, "project", "projects")}.`,
  "home.state.empty": "No projects yet.",
  "home.unchecked": (names: string) =>
    `Status reads didn't finish for ${names}. Open those projects to see the read errors.`,
  "problems.project": "project problems",
  "problems.unchecked": (sources: string) =>
    `Some checks failed to load (${sources}). Refresh to try again.`,
  "home.recent": "Recent projects",
  "home.firstProject": "Create your first project",
  "home.firstProject.body":
    "A project holds the services that belong together, such as a website and its database.",
  "home.openBackups": "View backups",
  "home.openMembers": "View members",
  "home.openTokens": "View API tokens",
  "home.lockedOut": (n: number, name: string) =>
    n === 1 ? `${name} can't sign in.` : `${n} members can't sign in.`,
  "home.lockedOut.fix":
    "There is no sign-in method and no valid invitation. Send a new invitation.",
  "home.expiredTokens": (n: number, name: string) =>
    n === 1 ? `The API token ${name} has expired.` : `${n} API tokens have expired.`,
  "home.expiredTokens.fix":
    "Requests using expired tokens are rejected. Replace any you still need and delete any you don't.",
  "home.lastKnown": "Last known",
  "home.affects": "Affects",
  "home.openCluster": "View cluster",
  "home.inProgress": "In progress",
  "origin.component": "Caused by a cluster component",
  "origin.component.hint":
    "A component the cluster runs for every project causes it, such as the ingress controller or cluster DNS.",
  "origin.zeabur": "Caused by Zeabur OSS",
  "origin.zeabur.hint": "Zeabur OSS itself causes it. Report it with the copied diagnosis.",
  "fixer.componentOwner": "This needs the component's owner.",
  "fixer.componentOwner.lead": "This needs the component's owner: ",
  "problems.domains": (n: number) => plural(n, "domain", "domains"),
  "problems.services": (n: number) => plural(n, "service", "services"),
  "problems.servicesIn": (n: number, projects: number) =>
    `${plural(n, "service", "services")} in ${plural(projects, "project", "projects")}`,
  "problems.same": (n: number) =>
    n === 1 ? "1 more service has the same problem." : `${n} more services have the same problem.`,
  "problems.causedBy": "Caused by",
  "timeline.truncated": "Showing the newest 200 changes; older ones are left out.",
  "timeline.empty":
    "Nothing has changed lately. The cluster keeps events for about an hour and one write per tool.",
  "timeline.by": (who: string) => `by ${who}`,
  "timeline.tool.zeabur": "Zeabur OSS",
  "timeline.tool.helm": "Helm",
  "timeline.tool.argoCd": "Argo CD",
  "timeline.tool.flux": "Flux",
  "timeline.tool.kubectl": "kubectl",
  "timeline.tool.autoscaler": "the autoscaler",
  "trace.step.dns": "DNS",
  "trace.step.address": "Entry address",
  "trace.step.controller": "Ingress controller",
  "trace.step.certificate": "Certificate",
  "trace.step.route": "Route",
  "trace.step.service": "Private address",
  "trace.step.targetPort": "Port",
  "trace.step.ready": "Ready replicas",
  "trace.expected": "Expected",
  "trace.saw": "Found",
  "trace.fix": "Fix it",
  "trace.fixTitle": (address: string) => `Fix the way to ${address}`,
  "rollout.rollBack": (name: string) => `Roll back ${name}`,
  "rollout.rollBackButton": "Roll back",
  "sentence.release.changed.first": () => "First deployment",
  "sentence.release.changed.image": () => "Image updated",
  "sentence.release.changed.variables": (p: P) =>
    `${plural(Number(p.count), "variable", "variables")} changed`,
  "sentence.release.changed.command": () => "Start command changed",
  "sentence.release.changed.healthCheck": () => "Health check changed",
  "sentence.release.changed.resources": () => "CPU or memory changed",
  "sentence.release.changed.ports": () => "Ports changed",
  "sentence.release.changed.storage": () => "Mounts changed",
  "sentence.release.changed.containers": () => "Containers added or removed",
  "sentence.release.changed.order": () => "Order changed",
  "sentence.release.changed.other": (p: P) =>
    `${plural(Number(p.count), "setting", "settings")} changed`,
  "sentence.release.changed.reloaded": () => "Restarted for a changed config file or secret",
  "sentence.release.changed.restarted": () => "Restarted",
  "sentence.release.setting.image": (p: P) => `Image${p.container ? ` (${p.container})` : ""}`,
  "sentence.release.setting.variable": (p: P) =>
    `Variable ${p.name}${p.container ? ` (${p.container})` : ""}`,
  "sentence.release.setting.variablesFrom": (p: P) =>
    `Variables from config files and secrets${p.container ? ` (${p.container})` : ""}`,
  "sentence.release.setting.command": (p: P) =>
    `Start command${p.container ? ` (${p.container})` : ""}`,
  "sentence.release.setting.args": (p: P) =>
    `Start arguments${p.container ? ` (${p.container})` : ""}`,
  "sentence.release.setting.readiness": (p: P) =>
    `Readiness check${p.container ? ` (${p.container})` : ""}`,
  "sentence.release.setting.liveness": (p: P) =>
    `Liveness check${p.container ? ` (${p.container})` : ""}`,
  "sentence.release.setting.startup": (p: P) =>
    `Startup check${p.container ? ` (${p.container})` : ""}`,
  "sentence.release.setting.cpuRequest": (p: P) =>
    `CPU reserved${p.container ? ` (${p.container})` : ""}`,
  "sentence.release.setting.cpuLimit": (p: P) =>
    `CPU maximum${p.container ? ` (${p.container})` : ""}`,
  "sentence.release.setting.memoryRequest": (p: P) =>
    `Memory reserved${p.container ? ` (${p.container})` : ""}`,
  "sentence.release.setting.memoryLimit": (p: P) =>
    `Memory maximum${p.container ? ` (${p.container})` : ""}`,
  "sentence.release.setting.ports": (p: P) => `Ports${p.container ? ` (${p.container})` : ""}`,
  "sentence.release.setting.mount": (p: P) =>
    `Mount ${p.path}${p.container ? ` (${p.container})` : ""}`,
  "sentence.release.setting.volume": (p: P) =>
    `Disk ${p.name}${p.container ? ` (${p.container})` : ""}`,
  "sentence.release.setting.container": (p: P) => `Container ${p.name}`,
  "sentence.release.setting.variableOrder": (p: P) =>
    `Order of variables${p.container ? ` (${p.container})` : ""}`,
  "sentence.release.setting.initContainerOrder": () => "Order of init containers",
  "sentence.release.setting.containerOrder": () => "Order of containers",
  "sentence.release.setting.field": (p: P) =>
    `Other setting ${p.path}${p.container ? ` (${p.container})` : ""}`,
  "sentence.timeline.changed.created": () => "Created",
  "sentence.timeline.changed.replicas": () => "Number of replicas changed",
  "sentence.timeline.changed.deployed": () => "New version deployed",
  "sentence.timeline.changed.settings": () => "Settings changed",
  "sentence.timeline.changed.configMap": (p: P) => `Config file ${p.name} changed`,
  "sentence.timeline.changed.secret": (p: P) => `Secret ${p.name} changed`,
  "sentence.failure.check.logs.empty": (p: P) =>
    `Nothing was logged before it stopped${p.exitCode ? ` (exit code ${p.exitCode})` : ""}.`,
  "sentence.failure.check.logs.written": (p: P) =>
    `The last lines before it stopped are in the logs${p.exitCode ? ` (exit code ${p.exitCode})` : ""}.`,
  "sentence.failure.check.logs.notRead": () => "Couldn't read the logs.",
  "sentence.failure.check.config.fine": () =>
    "The image was downloaded, and the settings the app refers to exist.",
  "sentence.failure.check.memory.fine": (p: P) =>
    `Nothing shows that it was stopped for its memory use${p.limit ? ` (maximum ${p.limit})` : ""}.`,
  "sentence.failure.check.node.fine": (p: P) =>
    `${p.node} is ready, and has memory and disk space available.`,
  "sentence.failure.check.node.trouble": (p: P) =>
    `${p.node} isn't ready, is low on memory or disk space, or has a network problem.`,
  "sentence.failure.check.node.notRead": (p: P) => `Couldn't read the status of ${p.node}.`,
  "sentence.timeline.release": (p: P) =>
    `Release #${p.revision}${p.images ? ` uses ${p.images}` : ""}${p.changeCause ? ` (${p.changeCause})` : ""}.`,
  "sentence.timeline.write.zeabur": (p: P) => `Zeabur OSS last changed ${p.fields || "it"}.`,
  "sentence.timeline.write.helm": (p: P) => `Helm last changed ${p.fields || "it"}.`,
  "sentence.timeline.write.argoCd": (p: P) =>
    `Argo CD (${p.manager}) last changed ${p.fields || "it"}.`,
  "sentence.timeline.write.flux": (p: P) => `Flux (${p.manager}) last changed ${p.fields || "it"}.`,
  "sentence.timeline.write.kubectl": (p: P) =>
    `kubectl (${p.manager}) last changed ${p.fields || "it"}.`,
  "sentence.timeline.write.autoscaler": () =>
    "The autoscaler (HorizontalPodAutoscaler) last changed the number of replicas.",
  "sentence.timeline.write.controller": (p: P) =>
    `Kubernetes (${p.manager}) last changed ${p.fields || "it"}.`,
  "sentence.timeline.write.other": (p: P) => `${p.manager} last changed ${p.fields || "it"}.`,
  "sentence.timeline.warning.crashLoop": (p: P) =>
    `${p.service} kept crashing and restarting (${plural(Number(p.count), "time", "times")}).`,
  "sentence.timeline.warning.evicted": (p: P) =>
    `The cluster evicted replicas of ${p.service} from their servers (${plural(Number(p.count), "warning", "warnings")}).`,
  "sentence.timeline.warning.unschedulable.claimMissing": (p: P) =>
    `${p.service} couldn't start: disk ${p.claim} doesn't exist (${plural(Number(p.count), "time", "times")}).`,
  "sentence.timeline.warning.unschedulable.claimUnbound": (p: P) =>
    `${p.service} couldn't start: its disk wasn't ready (${plural(Number(p.count), "time", "times")}).`,
  "sentence.timeline.warning.unschedulable.cpu": (p: P) =>
    `${p.service} waited for room: no server had enough CPU free (${plural(Number(p.count), "time", "times")}).`,
  "sentence.timeline.warning.unschedulable.memory": (p: P) =>
    `${p.service} waited for room: no server had enough memory free (${plural(Number(p.count), "time", "times")}).`,
  "sentence.timeline.warning.unschedulable.placement": (p: P) =>
    `${p.service} waited for a server it is allowed to run on (${plural(Number(p.count), "time", "times")}).`,
  "sentence.timeline.warning.unschedulable.other": (p: P) =>
    `${p.service} waited for a server to run on (${plural(Number(p.count), "time", "times")}).`,
  "sentence.timeline.warning.imagePull": (p: P) =>
    `${p.service} couldn't download its image (${plural(Number(p.count), "time", "times")}).`,
  "sentence.timeline.warning.probe": (p: P) =>
    `${p.service} failed a health check (${plural(Number(p.count), "time", "times")}).`,
  "sentence.timeline.warning.failedCreate": (p: P) =>
    `${p.service} couldn't create a replica (${plural(Number(p.count), "time", "times")}).`,
  "sentence.timeline.warning.other": (p: P) =>
    p.reason === "BackOff"
      ? `${p.service} keeps failing, so the cluster waits longer between retries (${plural(Number(p.count), "warning", "warnings")}).`
      : `${p.reason} on ${p.service} (${plural(Number(p.count), "time", "times")}).`,
  "sentence.timeline.termination.oomKilled": (p: P) =>
    `${containerEn(p)} ran out of memory and was stopped.`,
  "sentence.timeline.termination.exited": (p: P) =>
    `${containerEn(p)} ended with exit code ${p.exitCode}${p.reason ? ` (${p.reason})` : ""}.`,
  "sentence.rollout.progressing": (p: P) =>
    `${p.name} is rolling out: ${p.updated} of ${plural(Number(p.desired), "replica runs", "replicas run")} the new release.`,
  "sentence.rollout.done": (p: P) =>
    `${p.name} is rolled out: every replica runs the current release.`,
  "sentence.rollout.paused": (p: P) =>
    `The rollout of ${p.name} is paused; new replicas start once it is resumed.`,
  "sentence.rollout.waitsForDeletion": (p: P) =>
    `${p.name} replaces a replica only after you delete it (OnDelete). Replicas on the new version: ${p.updated} of ${p.desired}.`,
  "sentence.rollout.stuck.crashLoop": (p: P) =>
    `The rollout of ${p.name} is stuck: a new replica keeps crashing.`,
  "sentence.rollout.stuck.outOfMemory": (p: P) =>
    `The rollout of ${p.name} is stuck: a new replica runs out of memory.`,
  "sentence.rollout.stuck.imagePull": (p: P) =>
    `The rollout of ${p.name} is stuck: a new replica can't download its image.`,
  "sentence.rollout.stuck.unschedulable": (p: P) =>
    `The rollout of ${p.name} is stuck: a new replica is waiting for a server to run on.`,
  "sentence.rollout.stuck.quota": (p: P) =>
    `The rollout of ${p.name} is stuck: the project's limit refuses new replicas.`,
  "sentence.rollout.stuck.configMissing": (p: P) =>
    `The rollout of ${p.name} is stuck: a new replica reads a secret or config that doesn't exist.`,
  "sentence.rollout.stuck.runFailed": (p: P) =>
    `The rollout of ${p.name} is stuck: a new replica's run failed.`,
  "sentence.rollout.stuck.podSecurity": (p: P) =>
    `The rollout of ${p.name} is stuck: security settings keep a new replica from starting.`,
  "sentence.rollout.stuck.deadlineExceeded": (p: P) =>
    `The rollout of ${p.name} is stuck: it made no progress before its deadline.`,
  "sentence.rollout.stuck.notReady": (p: P) =>
    `${p.name} has a replica that hasn't been ready for over 10 minutes.`,
  "sentence.rollout.stuck.replicaFailure": (p: P) =>
    `The rollout of ${p.name} is stuck: the cluster can't create a new replica.`,
  // ia:start
  "preview.starts": "What starts",
  "preview.restarts": "What restarts",
  "preview.stops": "What stops",
  "preview.roll.onDelete": (name: string) =>
    `${name} uses its new settings only when you delete its old replicas.`,
  "preview.scale": (name: string, from: number, to: number) =>
    `${name} goes from ${from} to ${plural(to, "replica", "replicas")}.`,
  "preview.start": (name: string, replicas: number) =>
    `${name} starts ${plural(replicas, "replica", "replicas")}.`,
  "preview.stop": (name: string) => `${name} stops.`,
  "preview.database": (name: string, engine: string, replicas: number) =>
    `The ${engine} database ${name} starts ${plural(replicas, "replica", "replicas")}.`,
  "preview.domain": (host: string) => `Adds the domain ${host}.`,
  "preview.pendingRestart": (name: string) => `${name} keeps the old value until it restarts.`,
  "plan.loss.understood": "I understand that this data is lost",
  "preview.dataLoss": "Data this loses",
  "preview.loss.claimDeleted": (claim: string, paths: string) =>
    `Deletes the disk ${claim}${paths ? ` and what is in ${paths}` : ""}.`,
  "preview.loss.emptyDir": (name: string, volume: string, paths: string) =>
    `${name} keeps ${paths || volume} in scratch space, which is emptied when its replicas are replaced.`,
  "preview.loss.container": (name: string, paths: string) =>
    `Data in ${paths} of ${name} isn't on a disk. Export it first.`,
  "preview.loss.statefulSet": (name: string) =>
    `The disks of ${name} are deleted with all their data.`,
  "preview.loss.removedReplicas": (name: string) =>
    `The disks of the removed replicas of ${name} are deleted with all their data.`,
  "preview.removals": "Settings this removes",
  "preview.removal": (path: string, name: string) => `Removes ${path} from ${name}, now`,
  "preview.leftOut": "(left out of your edit)",
  "env.pendingRestart": "Restart to use the new value",
  "env.restartByItself": "Restart automatically",
  "env.pendingRestartDetail": (pod: string) =>
    `The source of this value changed after ${pod} started. Restart the service to use the new value.`,
  // ia:end
  // files:start
  "files.places": "Places",
  "files.folders": "Folders",
  "files.list": "Files",
  "files.location": "Path",
  "files.typePath": "Go to a path",
  "files.noPath": (path: string) => `There is nothing at ${path}`,
  "files.expand": (name: string) => `Expand ${name}`,
  "files.collapse": (name: string) => `Collapse ${name}`,
  "files.back": "Back",
  "files.forward": "Forward",
  "files.up": "Up one folder",
  "files.search": "Search files",
  "files.searchHere": "Search this folder",
  "files.closeSearch": "Close search",
  "files.view": "View",
  "files.view.list": "List",
  "files.view.icons": "Icons",
  "files.add": "New",
  "files.keep": "Save and keep",
  "files.keepHint": "Use this version after a restart too",
  "files.moreSaves": "More ways to save",
  "files.saveSecret": "Save as a secret",
  "files.secretHint": "For a file with a password or key. It's kept too",
  "files.once": "Change only this replica",
  "files.onceHint": "Takes effect now, lost after a restart",
  "files.restore": "Restore the original file",
  "files.restoreReview": (path: string) =>
    `Remove the saved copy of ${path}. New replicas use the file from the image again.`,
  "files.deleteReview": (path: string) =>
    `Stop keeping ${path}. If the image has a file there, it will be visible again.`,
  "files.keepTitle": (path: string) => `Keep ${path}`,
  "files.keepReview": (name: string, path: string) =>
    `${name} will use this version of ${path} even after a restart.`,
  "files.readOnlyReview": (original: boolean) =>
    `The file will belong to root. The program can't change it and may fail to start if it tries. ${original ? "You can restore the original file" : "You can delete the file"} in Files.`,
  "files.passwordReview": "If the file contains a password or key, choose Save as a secret.",
  "files.unknownReview":
    "Files in the image can't be read while the service is stopped. A disk here hides any files already at this path. Start the service to see them in Files.",
  "files.noReplica": "You can add a file now. Browse the other files once a replica starts.",
  "files.newHint": "Enter the full path, including the file name.",
  "files.newFile.next": "Continue",
  "files.fromComputer": "Choose a file from your computer",
  "files.unpick": "Type the contents instead",
  "files.keepManaged": (tool: string) =>
    `${tool} manages this service. To keep a file, change it in ${tool}.`,
  "files.notHere": (path: string) => `This replica hasn't picked up ${path} yet.`,
  "sentence.files.file_too_large": () => "Can't keep files larger than 1 MiB.",
  "sentence.files.file_too_large.fix": () => "Put this file on a disk.",
  "sentence.files.file_mounted": () => "Another file or disk already uses this path.",
  "sentence.files.file_mounted.fix": () => "Choose a different path.",
  "sentence.files.file_absolute": () => "Enter a full file path starting with /.",
  "sentence.files.file_absolute.fix": () => "Include the file name, as in /app/settings.json.",
  "sentence.files.file_parent": () => "Can't use .. in the path.",
  "sentence.files.file_parent.fix": () => "Enter the full path from the root folder.",
  "sentence.files.file_link": () => "Can't keep a folder, a link or a file inside a linked folder.",
  "sentence.files.file_link.fix": () => "Use the file's real path.",
  "sentence.files.file_changed": () => "A newer version was saved while you were editing.",
  "sentence.files.file_changed.fix": () => "Copy your edits, then reopen it and compare.",
  "sentence.files.file_taken": () => "Another file in this project would be overwritten.",
  "sentence.files.file_taken.fix": () => "Choose another path to keep both files.",
  "sentence.files.file_encoding": () => "Couldn't read the file contents.",
  "sentence.files.file_encoding.fix": () => "Choose the file again.",
  "files.newFile": "New file",
  "files.newFolder": "New folder",
  "files.uploadFiles": "Upload files",
  "files.choose": "Choose files",
  "files.dropHere": "Drag files here to upload them.",
  "files.foldersLeftOut": "Folders can't be uploaded. Open the folder and drop its files.",
  "files.empty": "This folder is empty",
  "files.notFound": (text: string) => `Nothing matches “${text}”`,
  "files.loading": "Reading files…",
  "files.name": "Name",
  "files.modified": "Modified",
  "files.size": "Size",
  "files.actions": "Actions",
  "files.actionsFor": (name: string) => `Actions for ${name}`,
  "files.newName": "New name",
  "files.badName.slash": "A name can't contain /",
  "files.badName.reserved": "This name can't be used",
  "files.badName.taken": "This name is already in use",
  "files.mark.disk": "Disk",
  "files.mark.config": "Config file",
  "files.mark.secret": "Secret",
  "files.mark.temp": "Temporary",
  "files.mark.volume": "Mount",
  "files.mark.program": "Working directory",
  "files.mark.all": "All files",
  "files.mark.bucket": "Bucket",
  "files.open": "Open",
  "files.quickLook": "Quick look",
  "files.space": "Space",
  "files.cut": "Cut",
  "files.copy": "Copy",
  "files.paste": "Paste",
  "files.pasteInto": "Paste into this folder",
  "files.rename": "Rename",
  "files.download": "Download",
  "files.downloadMany": (n: number) => `Download ${n} items`,
  "files.downloadFile": "Download file",
  "files.copyPath": "Copy path",
  "files.pathCopied": "Path copied",
  "files.terminal": "Open in terminal",
  "files.delete": "Delete",
  "files.deleteMany": (n: number) => `Delete ${n} ${n === 1 ? "item" : "items"}`,
  "files.deleteThis": "Delete file",
  "files.selectAll": "Select all",
  "files.undo": "Undo",
  "files.refresh": "Refresh",
  "files.refreshed": "File list updated",
  "files.copied": (n: number) => (n === 1 ? "1 item copied" : `${n} items copied`),
  "files.moveRunning": (what: string, folder: string) => `Moving ${what} to ${folder}…`,
  "files.copyRunning": (what: string, folder: string) => `Copying ${what} to ${folder}…`,
  "files.moveDone": (what: string, folder: string) => `Moved ${what} to ${folder}`,
  "files.copyDone": (what: string, folder: string) => `Copied ${what} to ${folder}`,
  "files.renameRunning": (name: string) => `Renaming ${name}…`,
  "files.renamed": (name: string) => `Renamed to ${name}`,
  "files.making": "Creating…",
  "files.undoing": "Undoing…",
  "files.undone": "Undone",
  "files.deleted": (what: string) => `Deleted ${what}`,
  "files.deleting": "Deleting…",
  "files.deleteTitle": (name: string) => `Delete ${name}`,
  "files.deleteForever": "This can't be undone.",
  "files.deleteInside": "The files in the folder are deleted too. This can't be undone.",
  "files.counting": "Counting the files inside…",
  "files.deleteCounted": (n: number, size: string) =>
    n === 1
      ? `The file inside (${size}) is deleted too. This can't be undone.`
      : `The ${n.toLocaleString("en")} files inside (${size}) are deleted too. This can't be undone.`,
  "files.deleteMore": (n: number) =>
    `More than ${n.toLocaleString("en")} files inside are deleted too. This can't be undone.`,
  "files.databaseRisk":
    "The database is using these files. Without them it may not start, and data may be lost.",
  "files.taken": (name: string) => `${name} is already here`,
  "files.takenMany": (n: number) => `${n} ${n === 1 ? "name is" : "names are"} already in use here`,
  "files.takenNames": (names: string[], more: number) =>
    more > 0 ? `${names.join(", ")} and ${more} more` : names.join(", "),
  "files.replaceForever": "Replacing removes what is there now, and that can't be undone.",
  "files.replaceFolder": "To replace a folder, delete it first.",
  "files.skip": "Skip",
  "files.keepBoth": "Keep both",
  "files.replace": "Replace",
  "files.items": (n: number) => (n === 1 ? "1 item" : `${n.toLocaleString("en")} items`),
  "files.loaded": (n: number) => `${n.toLocaleString("en")} loaded`,
  "files.selected": (n: number) => `${n.toLocaleString("en")} selected`,
  "files.selectedSize": (n: number, size: string) => `${n.toLocaleString("en")} selected, ${size}`,
  "files.about": (parts: string[]) => parts.join(", "),
  "files.moreHere": "This folder has more files",
  "files.searchedLoaded": "Only the files already loaded are searched",
  "files.loadMore": "Load more",
  "files.foundFirst": (n: number) =>
    `Only the first ${n.toLocaleString("en")} matches are shown. Type more of the name to narrow the results.`,
  "files.firstOf": (shown: number, total: number) =>
    `Showing ${shown.toLocaleString("en")} of at least ${total.toLocaleString("en")} items. Search to find the rest.`,
  "files.previewHidden": "Open the file to see its contents",
  "files.noPreview": "This file can't be previewed",
  "files.tooLarge": (size: string) => `${size} is too large to preview`,
  "files.contents": (name: string) => `Contents of ${name}`,
  "files.contentsHidden": "The contents are hidden",
  "files.showContents": "Show contents",
  "files.hideContents": "Hide contents",
  "files.save": "Save changes",
  "files.saved": (name: string) => `Saved ${name}`,
  "files.unsaved": (name: string) => `${name} hasn't been saved`,
  "files.leaveBody": "If you leave, you'll lose your changes.",
  "files.outOfReach": "Can't open this folder here",
  "files.uploadsOver": "Upload finished",
  "files.uploadsDone": (n: number, folder: string) =>
    n === 1 ? `1 file uploaded to ${folder}` : `${n} files uploaded to ${folder}`,
  "bucketFiles.httpsOnly": "Files can't be opened here yet",
  "bucketFiles.httpsOnlyText": "This object storage accepts only HTTPS, which isn't supported yet.",
  "bucketFiles.httpsOnlyConnection":
    "Can't show connection details yet. This object storage accepts only HTTPS, which isn't supported yet.",
  "bucketFiles.gone": (bucket: string) => `The bucket ${bucket} is gone`,
  "bucketFiles.goneText": "Choose another bucket to see its files.",
  "bucketFiles.choose": "Choose a bucket",
  "bucketFiles.buckets": "Buckets",
  "files.stoppedContainer": (c: string) => `Container ${c} isn't running`,
  "files.replica": "Replica",
  "files.container": "Container",
  "files.notRunning": "Not running",
  "files.stoppedOnly": "The replica isn't running",
  "files.stoppedSources": "Only config files and secrets can be opened for now.",
  "files.stoppedBody": "You can browse the replica's files once it's running.",
  "files.changedMeanwhile":
    "The file changed after you opened it. Copy your text, then cancel to see the file as it is now.",
  "files.note.readOnly": "read-only",
  "files.note.image": "Choose Save and keep to use an edited file after a restart",
  "files.note.emptyDir": "Files here are deleted when the replica is replaced",
  "files.note.other": "These files come from another type of mount",
  "files.stoppedTitle": (replica: string) => `Replica ${replica} isn't running`,
  "files.stoppedWhy": (title: string, reason: string) => `${title} (${reason})`,
  "files.seeReplica": (replica: string) => `View replica ${replica}`,
  "files.keyElsewhere": (name: string) =>
    `This file can't be edited here. Open ${name} to view all its contents.`,
  "files.viaDebug": (name: string) =>
    `The image has no tar. Only files mounted in the debug container ${name} are available.`,
  "files.note.claim": (name: string) => `On disk ${name}, kept when the replica is replaced`,
  "files.note.configMap": (name: string) => `From config file ${name}, shared by all replicas`,
  "files.note.secret": (name: string) => `From secret ${name}, shared by all replicas`,
  "files.gone": "This replica is gone",
  "files.goneBody": "Choose another replica to see its files.",
  "files.goneContainer": "This container is gone",
  "files.goneContainerBody": "Choose another container to see its files.",
  "files.chooseReplica": "Choose a replica",
  "files.chooseContainer": "Choose a container",
  "files.notRunningTitle": "No replica is running",
  "files.notRunningBody":
    "Browsing files needs a running replica. Start one or wait for the rollout to finish. Files on disks are kept in the meantime.",
  "files.refusedWhat": "Browsing files",
  "files.refusedRbac":
    "Files are read and written through pods/exec, the same right as the terminal. A cluster administrator can grant it in this project alone:",
  "files.roleLabel": "Role and RoleBinding",
  "files.noToolsTitle": "Can't show the files in this image",
  "files.noToolsBody": "The image has no tar, which reads and writes the files.",
  "files.addDebugBody":
    "You can add a debug container (busybox) to this replica to read the mounted files. It can't read the image's own files and stays until the replica is replaced.",
  "files.addDebug": "Add a debug container",
  "files.addDebugWhat": "Adding a debug container",
  "files.debugStarting": "Starting the debug container…",
  "files.edit": (name: string) => `Edit ${name}`,
  "files.uploadTooLarge": (size: string) => `A file exceeds the ${size} limit per file.`,
  "files.uploading": (n: number) => (n === 1 ? "Uploading 1 file" : `Uploading ${n} files`),
  "files.uploaded": "Uploaded",
  "files.waiting": "Waiting",
  "files.failed": "Failed",
  "files.of": (done: string, total: string) => `${done} of ${total}`,
  "bucketFiles.noBuckets": "Create one on Overview, then upload files to it here.",
  "bucketFiles.openOverview": "Open Overview",
  "bucketFiles.refusedWhat": (bucket: string) => `Browsing the files in ${bucket}`,
  "sentence.files.kernel": () => "/proc, /sys and /dev are kernel interfaces, not ordinary files.",
  "sentence.files.kernel.fix": () => "Read them in the terminal.",
  "sentence.files.imageUnreachable": (p: P) => `The debug container can't reach ${p.path}.`,
  "sentence.files.imageUnreachable.fix": () => "Choose a folder mounted in the debug container.",
  "sentence.files.secret": (p: P) => `This file is mounted from the secret ${p.secret}.`,
  "sentence.files.secret.fix": () => "Read its value in the secret's editor, after revealing it.",
  "sentence.files.configMapReadOnly": (p: P) => `These files come from config file ${p.object}.`,
  "sentence.files.configMapReadOnly.fix": () => "Change them in the config file's editor.",
  "sentence.files.secretReadOnly": (p: P) => `These files come from secret ${p.object}.`,
  "sentence.files.secretReadOnly.fix": () => "Change them in the secret's editor.",
  "sentence.crowdsec.failed": (p: P) => `Couldn't run CrowdSec's command: ${p.detail}`,
  "sentence.crowdsec.failed.fix": () =>
    "Check that all Pods in the crowdsec project are running, then try again.",
  "sentence.databases.restoreSourceUnknown": () =>
    "Can't tell which backup this database was restored from.",
  "sentence.databases.restoreSourceUnknown.fix": () =>
    "On the original database, choose a backup and restore it into a new database.",
  "sentence.databases.exportFailed": (p: P) => `Couldn't start the database export: ${p.detail}`,
  "sentence.databases.exportFailed.fix": () =>
    "Check that the database is running, then try again.",
  "sentence.files.readOnly": (p: P) => `${p.path} is mounted read-only.`,
  "sentence.files.readOnly.fix": () => "Change the mount in Settings to write here.",
  "sentence.files.mountPoint": (p: P) => `${p.path} is or holds a mount point.`,
  "sentence.files.mountPoint.fix": () =>
    "A mount point can't be moved, copied, renamed, or deleted. Work with the files inside it.",
  "sentence.files.mountUnknown": (p: P) =>
    `The container didn't report where the disk at ${p.path} is mounted. Nothing was deleted or moved.`,
  "sentence.files.mountUnknown.fix": () =>
    "Work on this folder in the terminal. Deleting what's in the mount path empties the disk.",
  "sentence.files.noTools": (p: P) => `Container ${p.container} has no ${p.command}.`,
  "sentence.files.noTools.fix": () => "Add a debug container to read its disks.",
  "sentence.files.notFound": (p: P) => `${p.path} isn't there.`,
  "sentence.files.notFound.fix": () => "It may have been moved or deleted; go up a folder.",
  "sentence.files.permissionDenied": (p: P) => `The container's user may not change ${p.path}.`,
  "sentence.files.permissionDenied.fix": () =>
    "The container's user doesn't have permission to access this file. Run the image as a user that does, or change the disk's owner.",
  "sentence.files.readOnlyFileSystem": (p: P) => `${p.path} is on a read-only file system.`,
  "sentence.files.readOnlyFileSystem.fix": () => "Write to a disk instead.",
  "sentence.files.exists": (p: P) => `${p.path} already exists.`,
  "sentence.files.exists.fix": () => "Pick another name, or replace it.",
  "sentence.files.notADirectory": (p: P) => `A part of ${p.path} isn't a folder.`,
  "sentence.files.notADirectory.fix": () => "Go up a folder and look again.",
  "sentence.files.isADirectory": (p: P) => `${p.path} is a folder.`,
  "sentence.files.isADirectory.fix": () => "Open it instead.",
  "sentence.files.noSpace": () => "The disk is full.",
  "sentence.files.noSpace.fix": () => "Delete something, or make the disk larger in Settings.",
  "sentence.files.failed": (p: P) => `The container couldn't do this to ${p.path}.`,
  "sentence.files.failed.fix": (p: P) => `It said: ${p.message}`,
  "sentence.files.notAFile": (p: P) => `${p.path} isn't a file.`,
  "sentence.files.notAFile.fix": () => "Only files can be downloaded or previewed.",
  "sentence.files.tooLarge": (p: P) =>
    `The file is ${Math.ceil(Number(p.size) / 1e6)} MB, more than the ${Math.floor(Number(p.limit) / 1e6)} MB limit per transfer.`,
  "sentence.files.tooLarge.fix": () => "Copy it with kubectl cp instead.",
  "sentence.files.intoItself": (p: P) => `${p.path} can't be put inside itself.`,
  "sentence.files.intoItself.fix": () => "Pick another folder.",
  "sentence.files.tooLong": (p: P) => `The container is still working on ${p.path}.`,
  "sentence.files.tooLong.fix": () =>
    "The container will keep working. Refresh the folder in a while to see the result.",
  "sentence.files.sourceChanged": (p: P) => `${p.path} changed while it was being copied.`,
  "sentence.files.sourceChanged.fix": () =>
    "It's still where it was. Stop what writes to it and move it again, or copy it instead.",
  "sentence.files.left": (p: P) => `Couldn't finish replacing ${p.path}.`,
  "sentence.files.left.fix": (p: P) =>
    `Some files are still at ${p.left}. The container said: ${p.message}`,
  "sentence.files.changed": (p: P) => `${p.path} changed during the move.`,
  "sentence.files.changed.fix": (p: P) =>
    `What is there now was left alone. The version that was moved is at ${p.to}.`,
  "sentence.files.copyUnknown": (p: P) =>
    `The store didn't confirm the copy from ${p.from} to ${p.to}.`,
  "sentence.files.copyUnknown.fix": () =>
    "The original is still there. Copy it again and replace the file at the destination.",
  "sentence.files.copyRefused": () => "The store refused the copy.",
  "sentence.files.copyRefused.fix": () =>
    "The original was kept. Check the error details before trying again.",
  "sentence.files.uploadFailed": (p: P) => `The store didn't finish uploading ${p.path}.`,
  "sentence.files.uploadFailed.fix": () =>
    "Refresh the folder. If the file isn't there, check the error details and upload it again.",
  "sentence.files.reviewRestore": (p: P) =>
    `The pre-restore check for disk ${p.claim} and its service didn't pass.`,
  "sentence.files.reviewRestore.fix": () =>
    "Wait until no replica uses the disk and the StatefulSet has 0 replicas. Then review the restore plan again.",
  // files:end
}

export type Messages = typeof en
