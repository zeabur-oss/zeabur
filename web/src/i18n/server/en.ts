import { durationOf, items, joinWords, type P } from "@/i18n/sentence-parts"

const seconds = (n: number) => `${n} ${n === 1 ? "second" : "seconds"}`
const minutes = (n: number) => `${n} ${n === 1 ? "minute" : "minutes"}`
const words = (list: string[], and = false) => joinWords(list, ", ", and ? " and " : ", ")
const duration = (value: string | undefined) => durationOf(value, seconds, minutes)

const runTail = (p: P) =>
  `${p.output ? ` It printed: “${p.output}”.` : ""}${p.ownerMessage ? ` The ${p.ownerKind ?? "controller"} that runs it says: “${p.ownerMessage}”.` : ""}`

export const serverEn = {
  "sentence.diagnosis.crashLoop.why.backOff": (p: P) =>
    `The container has restarted ${p.restarts ?? ""} ${p.restarts === "1" ? "time" : "times"}. The cluster restarts it each time and waits longer between attempts, up to 5 minutes by default.`,
  "sentence.diagnosis.crashLoop.why.exitsZero": (p: P) =>
    `A service is meant to keep running. The cluster restarts it whenever its program exits, even if it exits normally. It has restarted ${p.restarts ?? ""} ${p.restarts === "1" ? "time" : "times"} so far.`,
  "sentence.diagnosis.runFailed.why.exitCode": (p: P) =>
    `A run counts as failed when its program ends with an exit code other than 0; this one ended with ${p.exitCode ?? ""}.${runTail(p)}`,
  "sentence.diagnosis.runFailed.why.gaveUp": (p: P) =>
    `${!p.backoffLimit || p.backoffLimit === "none" ? `The task stopped retrying. The last run ended with exit code ${p.exitCode ?? ""}.` : p.backoffLimit === "0" ? `The task doesn't retry a failed run. This run ended with exit code ${p.exitCode ?? ""}.` : `The task reached its retry limit of ${p.backoffLimit ?? ""}. The last run also ended with exit code ${p.exitCode ?? ""}.`}${runTail(p)}`,
  "sentence.diagnosis.outOfMemory.why.limit": (p: P) =>
    `Each replica may use at most ${p.limit ?? ""} of memory; at that point the system stops it at once, and the program can't catch it.`,
  "sentence.diagnosis.outOfMemory.why.noLimit": () =>
    "With no memory maximum, the program can keep using the server's memory until the server runs short. The system then stops the program using the most memory.",
  "sentence.diagnosis.imagePull.why": () =>
    "The cluster downloads the image before it starts the container, and keeps retrying, waiting longer each time, until the download works.",
  "sentence.diagnosis.probeFailure.why.liveness": (p: P) =>
    `${!p.period || p.period === "none" ? "When the restart check fails several times in a row, the cluster restarts the container." : `${p.periodDefault === "true" ? `${p.thresholdDefault === "true" ? `By default, the cluster checks every ${duration(p.period)} and restarts the container after ${p.threshold ?? ""} consecutive ${p.threshold === "1" ? "failure" : "failures"} (about ${duration(p.total)}).` : `The cluster checks every ${duration(p.period)} and restarts the container after ${p.threshold ?? ""} consecutive ${p.threshold === "1" ? "failure" : "failures"} (about ${duration(p.total)}). The default interval is ${duration(p.period)}.`}` : `The cluster checks every ${duration(p.period)} and restarts the container after ${p.threshold ?? ""} consecutive ${p.threshold === "1" ? "failure" : "failures"} (about ${duration(p.total)}).${p.thresholdDefault === "true" ? ` The default threshold is ${p.threshold ?? ""}.` : ""}`}`}`,
  "sentence.diagnosis.probeFailure.why.readiness": (p: P) =>
    `${!p.period || p.period === "none" ? "While the traffic check fails, the container gets no traffic from its private addresses." : `${p.periodDefault === "true" ? `${p.thresholdDefault === "true" ? `By default, the cluster checks every ${duration(p.period)}. After ${p.threshold ?? ""} consecutive ${p.threshold === "1" ? "failure" : "failures"} (about ${duration(p.total)}), the container gets no traffic from its private addresses until the check passes again.` : `The cluster checks every ${duration(p.period)}. After ${p.threshold ?? ""} consecutive ${p.threshold === "1" ? "failure" : "failures"} (about ${duration(p.total)}), the container gets no traffic from its private addresses until the check passes again. The default interval is ${duration(p.period)}.`}` : `The cluster checks every ${duration(p.period)}. After ${p.threshold ?? ""} consecutive ${p.threshold === "1" ? "failure" : "failures"} (about ${duration(p.total)}), the container gets no traffic from its private addresses until the check passes again.${p.thresholdDefault === "true" ? ` The default threshold is ${p.threshold ?? ""}.` : ""}`}`}`,
  "sentence.diagnosis.probeFailure.why.startup": (p: P) => {
    if (!p.period || p.period === "none")
      return "The other checks wait for the startup check. If it doesn't pass in time, the cluster restarts the container."
    const time = `${p.threshold ?? ""} \xD7 ${duration(p.period)} (${duration(p.total)})`,
      last = " If it doesn't pass by then, the cluster restarts it."
    if (p.periodDefault === "true" && p.thresholdDefault === "true")
      return `By default, the container has ${time} to pass the startup check.${last}`
    if (p.periodDefault === "true")
      return `The container has ${time} to pass the startup check.${last} A check every ${duration(p.period)} is the default.`
    return `The container has ${time} to pass the startup check.${last}${p.thresholdDefault === "true" ? ` ${p.threshold ?? ""} tries is the default.` : ""}`
  },
  "sentence.diagnosis.configMissing.cause.object": (p: P) =>
    `${p.container ?? ""} can't start: ${p.object === "Secret" ? `secret ${p.name ?? ""}` : `config file ${p.name ?? ""}`} doesn't exist.`,
  "sentence.diagnosis.configMissing.cause.key": (p: P) =>
    `${p.container ?? ""} can't start: ${p.object === "Secret" ? `secret ${p.name ?? ""}` : `config file ${p.name ?? ""}`} has no ${p.key ?? ""}.`,
  "sentence.diagnosis.configMissing.cause.unknown": (p: P) =>
    `${p.container ?? ""} can't start: a secret or config it reads is missing.`,
  "sentence.diagnosis.configMissing.cause.volume": (p: P) =>
    `${!p.container || p.container === "none" ? `Replica ${p.pod ?? ""}` : `${p.container ?? ""}`} can't start: mount ${p.volume ?? ""} comes from ${p.object === "Secret" ? `secret ${p.name ?? ""}` : `config file ${p.name ?? ""}`}, which doesn't exist.`,
  "sentence.diagnosis.configMissing.why": () =>
    "The cluster starts a container only once every secret and config it reads, and every key it names, exists.",
  "sentence.diagnosis.configMissing.why.volume": () =>
    "The cluster mounts everything before it starts a replica's containers. A secret or config file that doesn't exist can't be mounted, so the containers keep waiting.",
  "sentence.diagnosis.configMissing.fix.object": (p: P) =>
    `Add ${p.object === "Secret" ? `secret ${p.name ?? ""}` : `config file ${p.name ?? ""}`} to the project, or stop reading it.`,
  "sentence.diagnosis.configMissing.fix.key": (p: P) =>
    `Add ${p.key ?? ""} to ${p.object === "Secret" ? `secret ${p.name ?? ""}` : `config file ${p.name ?? ""}`}, or stop reading it.`,
  "sentence.diagnosis.configMissing.fix.unknown": () =>
    "The replica's events name what is missing; add it, or stop reading it.",
  "sentence.diagnosis.configMissing.fix.volume": (p: P) =>
    `Add ${p.object === "Secret" ? `secret ${p.name ?? ""}` : `config file ${p.name ?? ""}`} to the project, or remove mount ${p.volume ?? ""}.`,
  "sentence.diagnosis.unschedulable.cause.cpu": (p: P) =>
    `${p.service ?? ""} is waiting for room: no server has enough CPU free.`,
  "sentence.diagnosis.unschedulable.cause.memory": (p: P) =>
    `${p.service ?? ""} is waiting for room: no server has enough memory free.`,
  "sentence.diagnosis.unschedulable.cause.placement": (p: P) =>
    `${p.service ?? ""} is waiting for a server it's allowed to run on.`,
  "sentence.diagnosis.unschedulable.cause.other": (p: P) =>
    `${p.service ?? ""} is waiting for a server to run on.`,
  "sentence.diagnosis.unschedulable.why": (p: P) =>
    `Each replica runs on a server with enough capacity for the resources it reserves. The cluster reports: ${p.message ?? ""}`,
  "sentence.diagnosis.unschedulable.cause.claimMissing": (p: P) =>
    `${p.service ?? ""} can't start because the disk it mounts, ${p.claim ?? ""}, doesn't exist.`,
  "sentence.diagnosis.unschedulable.cause.claimUnbound": (p: P) =>
    `${p.service ?? ""} can't start because its disk isn't ready yet.`,
  "sentence.diagnosis.unschedulable.whyClaim": (p: P) =>
    `A replica starts only once its disks are ready. The cluster reports: ${p.message ?? ""}`,
  "sentence.diagnosis.unschedulable.fix.claimMissing": (p: P) =>
    `Create a disk named ${p.claim ?? ""}, or change the service to use one that exists.`,
  "sentence.diagnosis.unschedulable.fix.claimUnbound": () =>
    "The disk's events explain why it hasn't received storage yet. A common cause is that the cluster has no default storage class.",
  "sentence.diagnosis.unschedulable.fix.cpu": () =>
    "Reserve less CPU, run fewer replicas, or add a server.",
  "sentence.diagnosis.unschedulable.fix.memory": () =>
    "Reserve less memory, run fewer replicas, or add a server.",
  "sentence.diagnosis.unschedulable.fix.placement": () =>
    "Check where it is allowed to run (node selector, affinity, tolerations).",
  "sentence.diagnosis.unschedulable.fix.other": () =>
    "The replica's events have the scheduler's full answer.",
  "sentence.diagnosis.quotaBlocked.cause": (p: P) =>
    `${p.service ?? ""} can't start more replicas: the project's limit ${p.quota ?? ""} is reached.`,
  "sentence.diagnosis.quotaBlocked.why": (p: P) =>
    `The project limit ${p.quota ?? ""} caps what all its services may reserve together; the cluster refuses new replicas over it.`,
  "sentence.diagnosis.quotaBlocked.fix": () =>
    "Run fewer replicas, reserve less per replica, or ask a cluster administrator to raise the limit.",
  "sentence.diagnosis.podSecurity.cause.runsAsRoot": (p: P) =>
    `${p.container ?? ""} can't start: its image runs as root, and the service's security is Strict.`,
  "sentence.diagnosis.podSecurity.cause.nonNumericUser": (p: P) =>
    `${p.container ?? ""} can't start. The service uses Strict security, and the image specifies the user by name, so the cluster can't confirm that the user isn't root.`,
  "sentence.diagnosis.podSecurity.cause.refused": (p: P) =>
    `${p.service ?? ""} can't start replicas: the project's Pod Security level ${p.level ?? ""} refuses them.`,
  "sentence.diagnosis.podSecurity.why.runAsNonRoot": () =>
    "Strict security tells the cluster never to start a container as root. It checks the user the image runs as, and refuses root or a user it can't check.",
  "sentence.diagnosis.podSecurity.why.refused": (p: P) =>
    `The cluster refuses replicas that break the project's ${p.level ?? ""} level: ${p.breaks ?? ""}.`,
  "sentence.diagnosis.podSecurity.fix.compatible": () =>
    "Choose Compatible security in the service's settings. To keep Strict, use an image that runs without root, such as nginxinc/nginx-unprivileged instead of nginx, or put a numeric user such as USER 1000 in your Dockerfile.",
  "sentence.diagnosis.podSecurity.fix.numericUser": () =>
    "Set a numeric user ID in the image, for example by replacing USER nginx with USER 101. Or select Compatible security in the service's settings.",
  "sentence.diagnosis.podSecurity.fix.strict": () =>
    "The project allows only Strict services. Set security to Strict in the service's settings, or ask a cluster administrator to set the project's Pod Security level to baseline.",
  "sentence.diagnosis.podSecurity.fix.privileged": (p: P) =>
    `The project's ${p.level ?? ""} level doesn't allow some service settings. Remove those settings or ask a cluster administrator to allow them.`,
  "sentence.diagnosis.unreachable.cause.noService": (p: P) =>
    `Other services in the cluster can't reach ${p.service ?? ""} through a private address. It has no private address (Service) yet.`,
  "sentence.diagnosis.unreachable.cause.targetPort": (p: P) =>
    `${p.endpoint ?? ""} sends to port ${p.targetPort ?? ""}, which ${p.service ?? ""}'s containers don't declare${!p.ports || p.ports === "none" ? `` : ` (they declare ${p.ports ?? ""})`}.`,
  "sentence.diagnosis.routeNotAccepted.cause": (p: P) =>
    `Requests to the domain of ${p.route ?? ""} don't reach ${p.service ?? ""}: its entry point reports ${p.condition ?? ""} ${p.reason ?? ""}.`,
  "sentence.diagnosis.unreachable.why.noService": (p: P) =>
    `${!p.from || p.from === "none" ? `A route sends traffic to ${!p.endpoint || p.endpoint === "none" ? `${p.service ?? ""}` : `${p.endpoint ?? ""}`} by name, but only a private address (Service) with that name can receive it.` : `${p.from ?? ""} sends traffic to ${p.service ?? ""} by name, but only a private address (Service) with that name can receive it.`}`,
  "sentence.diagnosis.unreachable.why.targetPort": () =>
    "A private address forwards to the port it names; a named port must be one the containers declare.",
  "sentence.diagnosis.routeNotAccepted.why": () =>
    "A domain's entry point must accept the route and find the address it names before requests go through.",
  "sentence.diagnosis.unreachable.fix.noService": () =>
    "Add a private address (Service) so other services or a domain can send it traffic.",
  "sentence.diagnosis.unreachable.fix.targetPort": () =>
    "Point the private address at a port the containers declare.",
  "sentence.diagnosis.routeNotAccepted.fix": () =>
    "Check the route's entry point and the address it sends to; the route's status says which.",
  "sentence.diagnosis.unexplained.cause.waiting": (p: P) =>
    `${p.stuck === "true" ? `The rollout of ${p.service ?? ""} is stuck: the new replica ${p.pod ?? ""} is waiting (${p.reason ?? ""}).` : `${p.pod ?? ""} isn't running: ${p.container ?? ""} is waiting (${p.reason ?? ""}).`}`,
  "sentence.diagnosis.unexplained.cause.terminated": (p: P) =>
    `${p.stuck === "true" ? `The rollout of ${p.service ?? ""} is stuck: the new replica ${p.pod ?? ""} stopped (${p.reason ?? ""}).` : `${p.pod ?? ""} isn't running: ${p.container ?? ""} stopped (${p.reason ?? ""}).`}`,
  "sentence.diagnosis.unexplained.cause.pending": (p: P) =>
    `${p.stuck === "true" ? `The rollout of ${p.service ?? ""} is stuck: the new replica ${p.pod ?? ""} hasn't started (Pending).` : `${p.pod ?? ""} hasn't started (Pending).`}`,
  "sentence.diagnosis.unexplained.cause.notReady": (p: P) =>
    `${p.stuck === "true" ? `The rollout of ${p.service ?? ""} is stuck: the new replica ${p.pod ?? ""} ${!p.check || p.check === "none" ? `runs but isn't ready` : `runs but doesn't pass its traffic check (${p.check ?? ""})`}.` : `${p.pod ?? ""} ${!p.check || p.check === "none" ? `runs but isn't ready` : `runs but doesn't pass its traffic check (${p.check ?? ""})`}.`}`,
  "sentence.diagnosis.unexplained.cause.phase": (p: P) =>
    `${p.stuck === "true" ? `The rollout of ${p.service ?? ""} is stuck: the new replica ${p.pod ?? ""} is ${p.phase ?? ""}.` : `${p.pod ?? ""} is ${p.phase ?? ""}.`}`,
  "sentence.diagnosis.unexplained.cause.none": (p: P) =>
    `${p.stuck === "true" ? `The rollout of ${p.service ?? ""} is stuck.` : `${!p.reason || p.reason === "none" ? `${p.service ?? ""} is failing.` : `${p.service ?? ""} is failing (${p.reason ?? ""}).`}`}`,
  "sentence.diagnosis.unexplained.why.event": (p: P) =>
    `The newest event about it: ${p.event ?? ""}, “${p.note ?? ""}”.${!p.serving || p.serving === "none" ? `` : p.serving === "0" ? `` : p.serving === "1" ? ` The replica of the previous release still serves traffic.` : ` ${p.serving ?? ""} replicas of the previous release still serve traffic.`}`,
  "sentence.diagnosis.unexplained.why.noEvent": (p: P) =>
    `The cluster has recorded no event about it.${!p.serving || p.serving === "none" ? `` : p.serving === "0" ? `` : p.serving === "1" ? ` The replica of the previous release still serves traffic.` : ` ${p.serving ?? ""} replicas of the previous release still serve traffic.`}`,
  "sentence.diagnosis.unexplained.why.jobFailed": (p: P) =>
    `The task failed: ${p.reason ?? ""}${p.message ? `, “${p.message}”` : ""}.${p.ownerMessage ? ` The ${p.ownerKind ?? "controller"} that runs it says: “${p.ownerMessage}”.` : ""}${p.event ? ` The newest event about it: ${p.event}, “${p.note ?? ""}”.` : ""}`,
  "sentence.diagnosis.unexplained.fix.multiAttach": (p: P) =>
    `Check which replica and server are still using the disk for ${p.service ?? ""}. Wait until the disk is safely detached before trying again.`,
  "sentence.diagnosis.unexplained.fix.outOfMemory": () =>
    "Raise the memory maximum. Usage shows how close the program is to the maximum. The maximum doesn't reserve memory, so the server needs that much memory available.",
  "sentence.diagnosis.unexplained.fix.evictedDisk": () =>
    "The server ran out of disk space and stopped this replica. A new replica starts automatically. Data the old replica wrote outside its disks won't carry over. Keep data on a disk and logs small, or ask a cluster administrator to free up disk space on the server.",
  "sentence.diagnosis.unexplained.fix.evictedMemory": () =>
    "The server ran short of memory and stopped this replica first. Reserve close to the amount of memory it uses so it stops last. The memory stays reserved for the replica even when it's idle.",
  "sentence.diagnosis.unexplained.fix.evicted": () =>
    "The server ran short of resources and stopped this replica. A new replica starts automatically. The stopped replica's events show which resource ran short.",
  "sentence.diagnosis.unexplained.fix.waiting": (p: P) =>
    `View the events for replica ${p.pod ?? ""} to see what the server is waiting for.`,
  "sentence.diagnosis.unexplained.fix.terminated": (p: P) =>
    `Read ${p.pod ?? ""}'s logs and events for why it stopped.`,
  "sentence.diagnosis.unexplained.fix.pending": (p: P) =>
    `View the events for replica ${p.pod ?? ""} to see why it hasn't been scheduled or started.`,
  "sentence.diagnosis.unexplained.fix.notReady": (p: P) =>
    `Make sure the app answers where its traffic check looks, and read ${p.pod ?? ""}'s logs.`,
  "sentence.diagnosis.unexplained.fix.phase": (p: P) => `Open ${p.pod ?? ""}'s events and logs.`,
  "sentence.diagnosis.unexplained.fix.none": (p: P) => `Open ${p.service ?? ""}'s events.`,
  "sentence.diagnosis.unexplained.fix.jobFailed": () =>
    "Fix what the message says, then run the task again.",
  "sentence.diagnosis.unexplained.cause.replicaFailure": (p: P) =>
    `The cluster can't create replicas of ${p.service ?? ""}.`,
  "sentence.diagnosis.unexplained.why.replicaFailure": (p: P) =>
    `The cluster says: “${p.message ?? ""}”.`,
  "sentence.diagnosis.unexplained.fix.replicaFailure": () =>
    "Fix what the message says. The cluster keeps trying, so nothing needs restarting.",
  "sentence.diagnosis.wrongPort.cause": (p: P) =>
    `${p.container ?? ""} isn't listening on port ${p.port ?? ""}.`,
  "sentence.diagnosis.wrongPort.why": (p: P) =>
    `Zeabur OSS sets PORT to ${p.port ?? ""} and checks that port. The port has been refusing connections for over a minute.`,
  "sentence.diagnosis.wrongPort.fix.none": () =>
    "Have the app read PORT, or use the port it listens on. The app's logs usually show which port it uses. If the app listens only on 127.0.0.1, make it listen on 0.0.0.0.",
  "sentence.diagnosis.wrongPort.fix.declared": (p: P) =>
    `The image declares port ${p.to ?? ""}. Use that port or have the app read PORT. If the app listens only on 127.0.0.1, make it listen on 0.0.0.0.`,
  "sentence.diagnosis.buildFailed.cause": (p: P) =>
    p.serving === "true"
      ? `The newest build of ${p.service ?? ""} failed. The version before it still runs.`
      : `The build of ${p.service ?? ""} failed.`,
  "sentence.diagnosis.buildFailed.why.deployKey": () => "The Git host refused the deploy key.",
  "sentence.diagnosis.buildFailed.why.token": () => "The Git host refused the access token.",
  "sentence.diagnosis.buildFailed.why.outOfMemory": () => "The build ran out of memory.",
  "sentence.diagnosis.buildFailed.why.message": (p: P) => `The builder says: “${p.message ?? ""}”.`,
  "sentence.diagnosis.buildFailed.why.none": () => "The builder gave no reason.",
  "sentence.diagnosis.buildFailed.fix.deployKey": () =>
    "Add the key to the repository's deploy keys, without write access.",
  "sentence.diagnosis.buildFailed.fix.token": () =>
    "Check that the token can still read the repository.",
  "sentence.diagnosis.buildFailed.fix.outOfMemory": () =>
    "Raise this project's build memory, or make the build smaller.",
  "sentence.diagnosis.buildFailed.fix.steps": () => "Open the build to see which step failed.",
  "sentence.diagnosis.domain.cause.missing": (p: P) => `${p.address ?? ""} has no DNS record.`,
  "sentence.diagnosis.domain.cause.elsewhere": (p: P) =>
    `${p.address ?? ""} points to ${p.resolved ?? ""}, not to the cluster.`,
  "sentence.diagnosis.domain.cause.readAsAddress": (p: P) =>
    `${p.address ?? ""} points to ${p.resolved ?? ""}, not to the cluster.`,
  "sentence.diagnosis.domain.why.missing": () =>
    "Browsers look a domain up in DNS to find the server behind it.",
  "sentence.diagnosis.domain.why.elsewhere": () => "That's expected behind a CDN or proxy.",
  "sentence.diagnosis.domain.why.readAsAddress": () =>
    "sslip.io reads the number before the address as part of the address.",
  "sentence.diagnosis.domain.fix.missing": (p: P) =>
    p.records
      ? `Add this record at your DNS provider: ${p.records}`
      : "Ask a cluster administrator for the cluster's address, then add a record for it at your DNS provider.",
  "sentence.diagnosis.domain.fix.elsewhere": (p: P) =>
    p.records
      ? `Without a CDN or proxy, change the record to: ${p.records}`
      : "Without a CDN or proxy, change the record to the cluster's address.",
  "sentence.diagnosis.domain.fix.readAsAddress": () =>
    "Change the name so it ends in a letter, or write the address with dashes, such as 203-0-113-7.",
  "sentence.diagnosis.crashLoop.cause.exitCode": (p: P) =>
    `${p.container ?? ""} keeps crashing and restarting.`,
  "sentence.diagnosis.crashLoop.cause.exitsZero": (p: P) =>
    `${p.container ?? ""} keeps ending without an error, and restarting.`,
  "sentence.diagnosis.crashLoop.cause.notExecutable": (p: P) =>
    `${p.container ?? ""} can't run its command: the file isn't executable.`,
  "sentence.diagnosis.crashLoop.cause.commandNotFound": (p: P) =>
    `${p.container ?? ""} can't run its command: it isn't in the image.`,
  "sentence.diagnosis.crashLoop.cause.killed": (p: P) =>
    `${p.container ?? ""} keeps being killed, and restarting.`,
  "sentence.diagnosis.crashLoop.cause.terminated": (p: P) =>
    `${p.container ?? ""} keeps being stopped, and restarting.`,
  "sentence.diagnosis.crashLoop.fix.exitsZero": () =>
    "A service must keep running. Run one-off work as a task (Job).",
  "sentence.diagnosis.crashLoop.fix.command": () =>
    "Check the image's entrypoint, command, and args.",
  "sentence.diagnosis.crashLoop.fix.killed": () =>
    "Something killed it: check its memory use and its restart check.",
  "sentence.diagnosis.crashLoop.fix.terminated": () =>
    "Check its restart check, and what stops the program.",
  "sentence.diagnosis.crashLoop.fix.logs": () =>
    "The error is in the logs of the run before the restart.",
  "sentence.diagnosis.runFailed.fix.logs": () => "The error is in the logs of the run that failed.",
  "sentence.diagnosis.runFailed.cause.exitCode": (p: P) =>
    `${p.container ?? ""}'s last run failed.`,
  "sentence.diagnosis.runFailed.cause.exitsZero": (p: P) =>
    `${p.container ?? ""}'s last run ended unexpectedly.`,
  "sentence.diagnosis.runFailed.cause.notExecutable": (p: P) =>
    `${p.container ?? ""}'s last run couldn't start its command: the file isn't executable.`,
  "sentence.diagnosis.runFailed.cause.commandNotFound": (p: P) =>
    `${p.container ?? ""}'s last run couldn't find its command in the image.`,
  "sentence.diagnosis.runFailed.cause.killed": (p: P) =>
    `${p.container ?? ""}'s last run was killed.`,
  "sentence.diagnosis.runFailed.cause.terminated": (p: P) =>
    `${p.container ?? ""}'s last run was stopped.`,
  "sentence.diagnosis.outOfMemory.cause.limit": (p: P) =>
    `${p.container ?? ""} ran out of memory and was stopped.`,
  "sentence.diagnosis.outOfMemory.cause.noLimit": (p: P) =>
    `The system stopped ${p.container ?? ""} because the server ran short of memory.`,
  "sentence.diagnosis.outOfMemory.fix.limit": (p: P) =>
    `Raise the memory maximum${p.limit ? ` above ${p.limit}` : ""}. Usage shows how close the program is to the maximum. The maximum doesn't reserve memory, so the server needs that much memory available.`,
  "sentence.diagnosis.outOfMemory.fix.noLimit": () =>
    "Set how much memory it reserves, and its maximum, to fit what it uses.",
  "sentence.diagnosis.imagePull.cause.notFound": (p: P) =>
    `${p.container ?? ""} can't download its image ${p.image ?? ""}: the registry has no such image.`,
  "sentence.diagnosis.imagePull.cause.unauthorized": (p: P) =>
    `${p.container ?? ""} can't download its image: the registry refused the login.`,
  "sentence.diagnosis.imagePull.cause.rateLimited": (p: P) =>
    `${p.container ?? ""} can't download its image because the image registry is limiting requests.`,
  "sentence.diagnosis.imagePull.cause.unreachable": (p: P) =>
    `${p.container ?? ""} can't download its image: the registry can't be reached.`,
  "sentence.diagnosis.imagePull.cause.invalidName": (p: P) =>
    `${p.container ?? ""}'s image name ${p.image ?? ""} is wrong.`,
  "sentence.diagnosis.imagePull.cause.unknown": (p: P) =>
    `${p.container ?? ""} can't download its image ${p.image ?? ""}.`,
  "sentence.diagnosis.imagePull.fix.notFound": () => "Check the image's name and version tag.",
  "sentence.diagnosis.imagePull.fix.unauthorized": () =>
    "Add or correct the login for the image registry in the service's image settings.",
  "sentence.diagnosis.imagePull.fix.rateLimited": () => "Sign in to the registry, or use a mirror.",
  "sentence.diagnosis.imagePull.fix.unreachable": () => "Check the server's network and DNS.",
  "sentence.diagnosis.imagePull.fix.invalidName": () => "Fix the image name.",
  "sentence.diagnosis.imagePull.fix.unknown": () =>
    "The replica's events have the registry's answer.",
  "sentence.diagnosis.probeFailure.cause.liveness": (p: P) =>
    `${p.container ?? ""}'s restart check failed ${p.count ?? ""} ${p.count === "1" ? "time" : "times"}${!p.output || p.output === "none" ? "." : `: ${p.output ?? ""}`}`,
  "sentence.diagnosis.probeFailure.cause.readiness": (p: P) =>
    `${p.container ?? ""}'s traffic check failed ${p.count ?? ""} ${p.count === "1" ? "time" : "times"}${!p.output || p.output === "none" ? "." : `: ${p.output ?? ""}`}`,
  "sentence.diagnosis.probeFailure.cause.startup": (p: P) =>
    `${p.container ?? ""} didn't finish starting in time.`,
  "sentence.diagnosis.probeFailure.fix.liveness": () =>
    "Check the restart check's path, port, and timing in Health checks.",
  "sentence.diagnosis.probeFailure.fix.readiness": () =>
    "Check the traffic check's path, port, and timing in Health checks.",
  "sentence.diagnosis.probeFailure.fix.startup": () =>
    "If it only starts slowly, allow more time in Health checks; if it should be up by now, its logs say why.",
  "sentence.gap.denominator": (p: P) =>
    `HPA ${p.name ?? ""} needs requests for ${p.target ?? ""} to calculate utilization. Check ${p.missing ?? ""} on the running pods.`,
  "sentence.gap.metric": (p: P) =>
    `HPA ${p.name ?? ""} couldn't read a scaling metric (${p.reason ?? ""}). Check the metric provider and HPA events.`,
  "sentence.gap.capped": (p: P) =>
    `HPA ${p.name ?? ""} needs more than ${p.max ?? ""} replicas. Check capacity before raising the maximum.`,
  "sentence.gap.conflict": (p: P) =>
    `Multiple autoscalers target ${p.name ?? ""} (${p.autoscalers ?? ""}). Choose one to manage the replica count.`,
  "sentence.gap.budget": (p: P) =>
    `${Number(p.count) === 1 ? `${p.count ?? ""} replica is` : `All ${p.count ?? ""} replicas are`} healthy, but budget ${p.name ?? ""} allows no evictions. Check availability requirements before draining a server.`,
  "sentence.gap.overlap": (p: P) =>
    `Replica ${p.name ?? ""} matches multiple disruption budgets (PodDisruptionBudget): ${p.budgets ?? ""}. Review their selectors before maintenance.`,
  "sentence.gap.unmatched": (p: P) =>
    `Service ${p.name ?? ""} matches no pod or workload template. Check the labels against ${p.selector ?? ""}.`,
  "sentence.gap.backendMissing": (p: P) =>
    `Ingress ${p.name ?? ""} points to missing Service ${p.backend ?? ""}. Check the backend name in this namespace.`,
  "sentence.gap.backendPort": (p: P) =>
    `Ingress ${p.name ?? ""} references ${p.port ?? ""}, which Service ${p.backend ?? ""} doesn't expose. Check the Service port name or number.`,
  "sentence.gap.governing": (p: P) =>
    `StatefulSet ${p.name ?? ""} names a missing Service (${p.backend ?? ""}). Check serviceName and the replicas' DNS records.`,
  "sentence.gap.envConfig": (p: P) =>
    `${p.name ?? ""} reads ConfigMap values into environment variables (${p.refs ?? ""}). Restart affected containers after changing these values.`,
  "sentence.gap.mountConfig": (p: P) =>
    `${p.name ?? ""} mounts files from a ConfigMap using subPath (${p.refs ?? ""}). Recreate the pods to refresh mounted files.`,
  "sentence.gap.rolloutVolume": (p: P) =>
    `During a rollout of ${p.name ?? ""}, two pods may need ${p.claim ?? ""} (${p.mode ?? ""}) at once. Check placement. ReadWriteOnce allows sharing only on the same server. ReadWriteOncePod allows just one pod.`,
  "sentence.gap.binding": (p: P) =>
    `${p.name ?? ""} uses nodeName to select server ${p.node ?? ""} directly. This skips the scheduling step needed to bind the pending disk claim ${p.claim ?? ""}. Use nodeSelector so the scheduler can trigger binding.`,
  "sentence.gap.schedule": (p: P) =>
    `CronJob ${p.name ?? ""} allows only ${p.seconds ?? ""}s to start. A controller check can miss this window. Consider at least 10s.`,
  "sentence.gap.paused": (p: P) =>
    `Deployment ${p.name ?? ""} is paused and fewer than ${p.desired ?? ""} replicas are updated. Resume when ready to continue.`,
  "sentence.gap.probePort": (p: P) =>
    `Health checks on ${p.name ?? ""} use port names their containers don't declare (${p.ports ?? ""}). Check the names in each container's ports field.`,
  "sentence.gap.lost": (p: P) =>
    `Disk claim (PVC) ${p.name ?? ""} no longer has its original disk. Check the disk and backups before replacing the claim.`,
  "sentence.gap.dnsEgress": (p: P) =>
    `The outbound network policy blocks ${p.name ?? ""} from reaching the standard cluster DNS server. Check which DNS server it uses and that server's UDP and TCP ports.`,
  "sentence.gap.resourceLimits.none": (p: P) =>
    `${p.container ?? ""} sets no reservations or usage limits for CPU or memory.`,
  "sentence.gap.resourceLimits.partial": (p: P) =>
    `${p.container ?? ""} doesn't set ${words(items(p.missing))}.`,
  "sentence.gap.healthChecks.none": (p: P) =>
    `${p.container ?? ""} has no traffic check; traffic can reach it before it's ready.`,
  "sentence.gap.healthChecks.livenessOnly": (p: P) =>
    `${p.container ?? ""} has a restart check but no traffic check.`,
  "sentence.gap.ingressToHttpRoute.retired": (p: P) =>
    `Ingress ${p.ingress ?? ""} uses ${p.class ?? ""}, whose controller is no longer maintained.`,
  "sentence.gap.networkPolicyNotEnforced": (p: P) =>
    `The cluster doesn't enforce connection rules (NetworkPolicy), so project ${p.namespace ?? ""} isn't isolated. Ask a cluster administrator to turn on enforcement.`,
  "sentence.gap.projectWithoutNetworkPolicy": (p: P) =>
    `Project ${p.namespace ?? ""} has no NetworkPolicy ${p.policy ?? ""}, so any replica in the cluster can reach its services.`,
  "sentence.gap.podSecurityWarn": (p: P) =>
    `Project ${p.namespace ?? ""} has no Pod Security warn label, so services that fall short of Strict can't be shown.`,
  "sentence.gap.storeOpen": (p: P) =>
    `Any replica in the cluster can connect to ${p.service ?? ""} in ${p.namespace ?? ""} and read every project's history in it.`,
  "sentence.gap.retiredIngressController": (p: P) =>
    `IngressClass ${p.class ?? ""} is served by ${p.controller ?? ""}, which is no longer maintained.`,
  "sentence.gap.danglingRoute.noService": (p: P) =>
    `${p.kind ?? ""} ${p.route ?? ""} references ${items(p.services).length === 1 ? "Service" : "Services"} ${words(items(p.services))}, which ${items(p.services).length === 1 ? "doesn't" : "don't"} exist in this project.`,
  "sentence.gap.danglingRoute.noGateway": (p: P) =>
    `HTTPRoute ${p.route ?? ""} references ${items(p.gateways).length === 1 ? "Gateway" : "Gateways"} ${words(items(p.gateways))}, which ${items(p.gateways).length === 1 ? "doesn't" : "don't"} exist.`,
  "sentence.gap.danglingRoute.noParent": (p: P) =>
    `HTTPRoute ${p.route ?? ""} names no Gateway, so it receives no traffic.`,
  "sentence.gap.danglingRoute.notAccepted": (p: P) =>
    `No Gateway has accepted HTTPRoute ${p.route ?? ""}${!p.reason || p.reason === "none" ? `` : ` (${p.reason ?? ""})`}, so it receives no traffic.`,
  "sentence.gap.blockedConnection": (p: P) =>
    `${p.at === "egress" ? `${p.from ?? ""}'s variables point to ${p.to ?? ""}, but ${p.from ?? ""}'s own NetworkPolicy blocks the outgoing connection.` : p.at === "both" ? `${p.from ?? ""}'s variables point to ${p.to ?? ""}, but NetworkPolicy blocks the connection at both ends.` : `${p.from ?? ""}'s variables point to ${p.to ?? ""}, but ${p.to ?? ""}'s NetworkPolicy doesn't let ${p.from ?? ""} in.`}`,
  "sentence.gap.noNetworkPolicy": (p: P) =>
    `No NetworkPolicy protects ${words(items(p.services))}: any replica in the cluster can reach ${items(p.services).length === 1 ? `it` : `them`}. Policies only work if the cluster's network plugin enforces them.${
      !p.cuts || p.cuts === "none"
        ? ``
        : ` Isolating also blocks ${words(
            items(p.cuts).flatMap((item) =>
              item === "otherNamespaces"
                ? [`traffic from other namespaces`]
                : item === "outside"
                  ? [`traffic out of the cluster`]
                  : item === "published"
                    ? [`NodePort and LoadBalancer traffic`]
                    : item === "connections"
                      ? [`a connection between its services`]
                      : [],
            ),
            true,
          )}.`
    }`,
  "sentence.gap.volumeWithoutBackup": (p: P) => `Disk ${p.claim ?? ""} has no backup schedule.`,
  "sentence.gap.degradedVolume.degraded": (p: P) =>
    `Disk ${p.claim ?? ""} has ${p.ready ?? ""} of its ${p.replicas ?? ""} configured data copies available.`,
  "sentence.gap.degradedVolume.faulted": (p: P) =>
    `Disk ${p.claim ?? ""} has no usable copy of its data, so no service can mount it.`,
  "sentence.gap.databaseWithoutBackup": (p: P) =>
    `Database ${p.database ?? ""} has no backup schedule.`,
  "sentence.diagnosis.componentDown.cause.ingressController": (p: P) =>
    `The ingress controller ${p.workload ?? ""} is down: none of its replicas is ready.`,
  "sentence.diagnosis.componentDown.cause.certManager": (p: P) =>
    `cert-manager is down: no replica of ${p.workload ?? ""} is ready.`,
  "sentence.diagnosis.componentDown.cause.clusterDns": (p: P) =>
    `Cluster DNS is down: no replica of ${p.workload ?? ""} is ready.`,
  "sentence.diagnosis.componentDown.cause.metricsServer": (p: P) =>
    `metrics-server is down: no replica of ${p.workload ?? ""} is ready.`,
  "sentence.diagnosis.componentDown.why.ingressController": (p: P) =>
    `The ingress controller brings requests for public domains to the services they route to; while it is down, ${Number(p.domains) === 1 ? `${p.domains ?? ""} domain` : `${p.domains ?? ""} domains`} and ${Number(p.services) === 1 ? `${p.services ?? ""} service` : `${p.services ?? ""} services`} get no requests from outside the cluster.`,
  "sentence.diagnosis.componentDown.why.certManager": (p: P) =>
    `cert-manager issues and renews certificates for domains. While it's down, it can't issue or renew certificates for ${Number(p.domains) === 1 ? `${p.domains ?? ""} domain` : `${p.domains ?? ""} domains`}. Browsers reject expired certificates.`,
  "sentence.diagnosis.componentDown.why.clusterDns": (p: P) =>
    `Services find each other by name through cluster DNS; while it is down, ${Number(p.services) === 1 ? `${p.services ?? ""} service that calls` : `${p.services ?? ""} services that call`} another by name can't reach it.`,
  "sentence.diagnosis.componentDown.why.metricsServer": () =>
    "metrics-server measures what each replica uses; while it is down, usage figures are missing and autoscaling stops.",
  "sentence.diagnosis.componentDown.fix.ingressController": (p: P) =>
    `Check why ${p.workload ?? ""}${!p.namespace || p.namespace === "none" ? `` : ` in ${p.namespace ?? ""}`} has no ready replica; its events and logs say why.`,
  "sentence.diagnosis.componentDown.fix.certManager": (p: P) =>
    `Check why ${p.workload ?? ""}${!p.namespace || p.namespace === "none" ? `` : ` in ${p.namespace ?? ""}`} has no ready replica; its events and logs say why.`,
  "sentence.diagnosis.componentDown.fix.clusterDns": (p: P) =>
    `Check why ${p.workload ?? ""}${!p.namespace || p.namespace === "none" ? `` : ` in ${p.namespace ?? ""}`} has no ready replica; its events and logs say why.`,
  "sentence.diagnosis.componentDown.fix.metricsServer": (p: P) =>
    `Check why ${p.workload ?? ""}${!p.namespace || p.namespace === "none" ? `` : ` in ${p.namespace ?? ""}`} has no ready replica; its events and logs say why.`,
  "sentence.diagnosis.nodeSilent.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} servers stopped reporting to the cluster.`
      : `${p.node ?? ""} stopped reporting to the cluster.`,
  "sentence.diagnosis.nodeSilent.why": () =>
    "A server that isn't ready starts nothing new, and after a grace period, 5 minutes by default, the cluster removes its replicas so they can start elsewhere.",
  "sentence.diagnosis.nodeSilent.fix": (p: P) =>
    Number(p.nodes) > 1
      ? "Check whether these servers are on and whether their network and kubelet are working. Drain and replace any server that won't recover."
      : `Check whether server ${p.node ?? ""} is on and whether its network and kubelet are working. If it won't recover, drain and replace it.`,
  "sentence.diagnosis.nodeNotReady.cause": (p: P) =>
    Number(p.nodes) > 1 ? `${p.nodes ?? ""} servers aren't ready.` : `${p.node ?? ""} isn't ready.`,
  "sentence.diagnosis.nodeNotReady.why": () =>
    "A server that isn't ready starts nothing new, and after a grace period, 5 minutes by default, the cluster removes its replicas so they can start elsewhere.",
  "sentence.diagnosis.nodeNotReady.fix": (p: P) =>
    Number(p.nodes) > 1
      ? "Check whether these servers are on and whether their network and kubelet are working. Drain and replace any server that won't recover."
      : `Check whether server ${p.node ?? ""} is on and whether its network and kubelet are working. If it won't recover, drain and replace it.`,
  "sentence.diagnosis.nodeMemoryPressure.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} servers are out of memory.`
      : `${p.node ?? ""} is out of memory.`,
  "sentence.diagnosis.nodeMemoryPressure.why": () =>
    "The kubelet is stopping replicas to free memory.",
  "sentence.diagnosis.nodeMemoryPressure.fix": () =>
    "Stop or limit the services that use the most memory, or add memory to the server.",
  "sentence.diagnosis.nodeDiskPressure.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} servers are almost out of disk space.`
      : `${p.node ?? ""} is almost out of disk space.`,
  "sentence.diagnosis.nodeDiskPressure.why": () =>
    "The kubelet is removing unused images and stopping replicas to free space. New replicas can't start.",
  "sentence.diagnosis.nodeDiskPressure.fix": () =>
    "To free up space, delete old logs or service disks you no longer need, or expand the server's disk.",
  "sentence.diagnosis.nodePidPressure.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} servers are close to their process limits.`
      : `${p.node ?? ""} is close to its process limit.`,
  "sentence.diagnosis.nodePidPressure.why": () => "New processes and replicas may fail to start.",
  "sentence.diagnosis.nodePidPressure.fix": () =>
    "Find the service that starts too many processes, and restart or limit it.",
  "sentence.diagnosis.nodeNetworkUnavailable.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `Replica networking is unavailable on ${p.nodes ?? ""} servers.`
      : `Replica networking is unavailable on ${p.node ?? ""}.`,
  "sentence.diagnosis.nodeNetworkUnavailable.why": () =>
    "Replicas there can't reach other replicas or services.",
  "sentence.diagnosis.nodeNetworkUnavailable.fix": () => "Check the network plugin on the server.",
  "sentence.diagnosis.nodeMemoryFull.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} servers have memory nearly full (up to ${p.percent ?? ""}%).`
      : `${p.node ?? ""} uses ${p.percent ?? ""}% of its memory.`,
  "sentence.diagnosis.nodeMemoryFull.why": (p: P): string =>
    p.severity === "fail"
      ? "Services may be stopped for lack of memory at any moment."
      : "When it fills up, services are stopped to free memory.",
  "sentence.diagnosis.nodeMemoryFull.fix": () =>
    "Set memory limits on the services that use the most, stop one you don't need, or add memory.",
  "sentence.diagnosis.nodeDiskFull.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} servers have disks nearly full (up to ${p.percent ?? ""}%).`
      : `${p.node ?? ""} uses ${p.percent ?? ""}% of its disk.`,
  "sentence.diagnosis.nodeDiskFull.why": (p: P): string =>
    p.severity === "fail"
      ? "The cluster is about to stop replicas to free space."
      : "From 90% the cluster stops replicas to free space.",
  "sentence.diagnosis.nodeDiskFull.fix": () =>
    "Delete old logs or service disks you no longer need, or expand the server's disk.",
  "sentence.nodeIssue.notReady": () => "not ready",
  "sentence.nodeIssue.memoryPressure": () => "memory is running low",
  "sentence.nodeIssue.diskPressure": () => "disk space has almost run out",
  "sentence.nodeIssue.networkUnavailable": () => "replicas have no network",
  "sentence.nodeIssue.memoryFull": (p: P) =>
    Number(p.nodes) > 1
      ? `up to ${p.percent ?? ""}% of memory is used`
      : `${p.percent ?? ""}% of memory is used`,
  "sentence.nodeIssue.diskFull": (p: P) =>
    Number(p.nodes) > 1
      ? `up to ${p.percent ?? ""}% of the disk is used`
      : `${p.percent ?? ""}% of the disk is used`,
  "sentence.nodeIssue.pidPressure": () => "the server is close to its process limit",
  "sentence.nodeIssue.cordoned": () => "taking no new replicas",
  "sentence.nodeIssue.draining": () => "replicas are moving off",
  "sentence.nodeIssue.maintenance": () => "in maintenance",
  "sentence.nodeIssue.reservedMemory": (p: P) =>
    Number(p.nodes) > 1
      ? `up to ${p.percent ?? ""}% of memory is reserved`
      : `${p.percent ?? ""}% of memory is reserved`,
  "sentence.nodeIssue.reservedCpu": (p: P) =>
    Number(p.nodes) > 1
      ? `up to ${p.percent ?? ""}% of CPU is reserved`
      : `${p.percent ?? ""}% of CPU is reserved`,
  "sentence.trace.dns.ok": (p: P) => `${p.host ?? ""} resolves.`,
  "sentence.trace.dns.notFound": (p: P) =>
    `${p.host ?? ""} doesn't resolve from inside the cluster. DNS outside the cluster may still answer, so resolution there is unknown.`,
  "sentence.trace.dns.unknown": (p: P) =>
    `${p.host ?? ""} wasn't looked up, or the lookup didn't answer in time.`,
  "sentence.trace.address.noStatus": (p: P) =>
    `${p.route ?? ""} has no address in its status yet, so the domain's address can't be compared with it.`,
  "sentence.trace.address.unresolved": (p: P) =>
    `The domain didn't resolve, so its address can't be compared with ${p.route ?? ""}'s.`,
  "sentence.trace.address.ok": (p: P) =>
    `The domain points to the address ${p.route ?? ""} is served on.`,
  "sentence.trace.address.elsewhere": (p: P) =>
    `The domain resolves to a different address from ${p.route ?? ""}. If there's a CDN or proxy in front of the cluster, it returns its own address.`,
  "sentence.trace.controller.classesUnreadable": (p: P) =>
    `Couldn't read the cluster's IngressClasses, so it's unclear which controller serves ${p.route ?? ""}.`,
  "sentence.trace.controller.classMissing": (p: P) =>
    `${p.route ?? ""} asks for IngressClass ${p.class ?? ""}, which the cluster doesn't have.`,
  "sentence.trace.controller.unreadable": (p: P) =>
    `Couldn't read the cluster's components, so it's unclear whether the Ingress controller for ${p.route ?? ""} is running.`,
  "sentence.trace.controller.notRecognised": (p: P) =>
    `Couldn't identify the Ingress controller${!p.controller || p.controller === "none" ? "" : ` ${p.controller ?? ""}`} for ${p.route ?? ""}, so it's unclear whether it's running.`,
  "sentence.trace.controller.ok": (p: P) =>
    `The ingress controller ${p.workload ?? ""} has a ready replica.`,
  "sentence.trace.controller.down": (p: P) =>
    `The ingress controller ${p.workload ?? ""} has no ready replica, so nothing serves ${p.route ?? ""}.`,
  "sentence.trace.certificate.defaultCertificate": (p: P) =>
    `${p.route ?? ""} turns on HTTPS for ${p.host ?? ""} without naming a secret, so the controller may serve its default certificate.`,
  "sentence.trace.certificate.ok": (p: P) =>
    `The certificate for ${p.host ?? ""} is issued${!p.until || p.until === "none" ? `` : `, valid until ${p.until ?? ""}`}.`,
  "sentence.trace.certificate.notReady": (p: P) =>
    `Certificate ${p.certificate ?? ""} for ${p.host ?? ""} isn't issued${!p.reason || p.reason === "none" ? `` : ` (${p.reason ?? ""})`}.`,
  "sentence.trace.certificate.issuing": (p: P) =>
    `cert-manager is issuing certificate ${p.certificate ?? ""} for ${p.host ?? ""}.`,
  "sentence.trace.certificate.pending": (p: P) =>
    `Certificate ${p.certificate ?? ""} for ${p.host ?? ""} has no result yet.`,
  "sentence.trace.certificate.unreadable": (p: P) =>
    `Couldn't read the project's secrets, so the certificate for ${p.host ?? ""} in secret ${p.secret ?? ""} can't be checked.`,
  "sentence.trace.certificate.notChecked": (p: P) =>
    `Secret ${p.secret ?? ""} exists. Whether it holds a valid certificate for ${p.host ?? ""} wasn't checked.`,
  "sentence.trace.certificate.secretMissing": (p: P) =>
    `${p.route ?? ""} reads the certificate for ${p.host ?? ""} from secret ${p.secret ?? ""}, which isn't in the project. The controller may serve a default certificate, which can't be checked.`,
  "sentence.trace.route.noStatus": (p: P) =>
    `Nothing has written ${p.route ?? ""}'s status yet, so it's unknown whether it's in effect.`,
  "sentence.trace.route.ok": (p: P) => `The controller reported an address for ${p.route ?? ""}.`,
  "sentence.trace.route.accepted": (p: P) => `A Gateway accepted ${p.route ?? ""}.`,
  "sentence.trace.route.notAccepted": (p: P) =>
    `${p.route ?? ""}'s entry point reports ${p.condition ?? ""} ${p.reason ?? ""}; requests don't go through.`,
  "sentence.trace.service.unreadable": (p: P) =>
    `Couldn't read the project's private addresses (Services). Can't check ${p.endpoint ?? ""}.`,
  "sentence.trace.service.missing": (p: P) =>
    `No private address (Service) is named ${p.endpoint ?? ""}.`,
  "sentence.trace.service.portMissing": (p: P) =>
    `Private address ${p.endpoint ?? ""} has no port ${p.port ?? ""}.`,
  "sentence.trace.service.selectsOther": (p: P) =>
    `Private address ${p.endpoint ?? ""} sends to other replicas, not ${p.service ?? ""}'s.`,
  "sentence.trace.service.ok": (p: P) =>
    `Private address ${p.endpoint ?? ""} sends to ${p.service ?? ""}.`,
  "sentence.trace.targetPort.unknown": (p: P) =>
    `Couldn't read the containers, so the port ${p.endpoint ?? ""} sends to wasn't checked.`,
  "sentence.trace.targetPort.notReached": (p: P) =>
    `Not checked: traffic stops before it reaches a port of ${p.endpoint ?? ""}.`,
  "sentence.trace.targetPort.mismatch": (p: P) =>
    `${p.endpoint ?? ""} sends to port ${p.targetPort ?? ""}, which the containers don't declare${!p.ports || p.ports === "none" ? `` : ` (they declare ${p.ports ?? ""})`}.`,
  "sentence.trace.targetPort.undeclared": (p: P) =>
    `The containers declare no ports, so whether they listen where ${p.endpoint ?? ""} sends is unknown.`,
  "sentence.trace.targetPort.ok": (p: P) =>
    `${p.endpoint ?? ""} sends to a port the containers declare.`,
  "sentence.trace.ready.scaledToZero": (p: P) => `${p.service ?? ""} is scaled to 0 replicas.`,
  "sentence.trace.ready.ok": (p: P) =>
    `Ready replicas of ${p.service ?? ""}: ${p.ready ?? ""} of ${p.pods ?? ""}.`,
  "sentence.trace.ready.starting": (p: P) =>
    `${p.service ?? ""} is starting; no replica is ready yet.`,
  "sentence.trace.ready.noneReady": (p: P) => `No replica of ${p.service ?? ""} is ready.`,
  "sentence.diagnosis.unreachable.cause.ingressClassMissing": (p: P) =>
    `Requests to the domain of ${p.route ?? ""} don't reach ${p.service ?? ""}: it asks for IngressClass ${p.class ?? ""}, which the cluster doesn't have.`,
  "sentence.diagnosis.unreachable.why.ingressClassMissing": () =>
    "An ingress controller serves only the Ingresses of its own class; with no such class, none serves this one.",
  "sentence.diagnosis.unreachable.fix.ingressClassMissing": (p: P) =>
    `Set ${p.route ?? ""}'s class to one the cluster has, or install the controller for ${p.class ?? ""}.`,
  "sentence.diagnosis.unreachable.cause.controllerDown": (p: P) =>
    `Requests to the domain of ${p.route ?? ""} don't reach ${p.service ?? ""}: the ingress controller ${p.workload ?? ""} has no ready replica.`,
  "sentence.diagnosis.unreachable.why.controllerDown": () =>
    "The ingress controller brings requests for a domain into the cluster; while none of its replicas is ready, nothing answers them.",
  "sentence.diagnosis.unreachable.fix.controllerDown": (p: P) =>
    `Check why ${p.workload ?? ""}${!p.namespace || p.namespace === "none" ? `` : ` in ${p.namespace ?? ""}`} has no ready replica; its events and logs say why.`,
  "sentence.diagnosis.unreachable.cause.certificateNotReady": (p: P) =>
    `HTTPS to ${p.host ?? ""} fails: certificate ${p.certificate ?? ""} isn't issued${!p.reason || p.reason === "none" ? `` : ` (${p.reason ?? ""})`}.`,
  "sentence.diagnosis.unreachable.why.certificateNotReady": (p: P) =>
    `cert-manager writes the certificate into secret ${p.secret ?? ""} once it is issued; until then the controller serves its default certificate, which browsers refuse.`,
  "sentence.diagnosis.unreachable.fix.certificateNotReady": (p: P) =>
    `Check the status and events for certificate ${p.certificate ?? ""} to see why it hasn't been issued.`,
  "sentence.diagnosis.unreachable.cause.backendPortMissing": (p: P) =>
    `A route to ${p.service ?? ""} names port ${p.port ?? ""}, which its private address ${p.endpoint ?? ""} doesn't have.`,
  "sentence.diagnosis.unreachable.why.backendPortMissing": () =>
    "A route sends to one port of a private address, by number or name; a port the address doesn't have receives nothing.",
  "sentence.diagnosis.unreachable.fix.backendPortMissing": (p: P) =>
    `Point the route at a port ${p.endpoint ?? ""} has, or add port ${p.port ?? ""} to ${p.endpoint ?? ""}.`,
  "sentence.diagnosis.unreachable.cause.selectsOther": (p: P) =>
    `A route to ${p.service ?? ""} sends to ${p.endpoint ?? ""}, which sends to other replicas, not ${p.service ?? ""}'s.`,
  "sentence.diagnosis.unreachable.why.selectsOther": () =>
    "A private address sends to the replicas whose labels match its selector.",
  "sentence.diagnosis.unreachable.fix.selectsOther": (p: P) =>
    `Make ${p.endpoint ?? ""}'s selector match ${p.service ?? ""}'s labels, or point the route at ${p.service ?? ""}'s own private address.`,
  "sentence.gap.databaseWithoutOperator.s3": (p: P) =>
    `${p.service ?? ""} runs ${p.software ?? ""} without an operator, and its disk has no backup schedule. ${p.operator ?? ""} supports S3 backups, multiple replicas, and automatic failover between replicas. The new database starts empty, so export the data and import it there.${p.tool ? ` ${p.tool} manages ${p.service ?? ""}, so make changes to it there.` : ""}`,
  "sentence.gap.databaseWithoutOperator.dragonfly": (p: P) =>
    `${p.service ?? ""} runs ${p.software ?? ""} without an operator, and its disk has no backup schedule. ${p.operator ?? ""} runs Dragonfly. You can turn on disk snapshots and automatic failover between replicas. Redis clients can connect directly. The new database starts empty, so copy over the data you need.${p.tool ? ` ${p.tool} manages ${p.service ?? ""}, so make changes to it there.` : ""}`,
  "sentence.gap.ephemeralData.none": (p: P) =>
    `${p.container ?? ""} stores ${p.software ?? ""} data at ${p.path ?? ""}, which isn't on a disk. The data is lost every time the replica is replaced.`,
  "sentence.gap.ephemeralData.statefulSet": (p: P) =>
    `${p.container ?? ""} stores ${p.software ?? ""} data at ${p.path ?? ""} without a disk that keeps it, so the data is lost every time the replica is replaced. This service can't get a disk after it's created. Export the data, delete the service, then create it again with a disk at ${p.path ?? ""}.`,
  "sentence.gap.ephemeralData.ephemeral": (p: P) =>
    `${p.container ?? ""} stores ${p.software ?? ""} data at ${p.path ?? ""} on a temporary disk. Replacing the replica deletes the disk and its data.`,
}
