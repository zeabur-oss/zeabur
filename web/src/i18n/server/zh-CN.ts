import { durationOf, items, joinWords, type P } from "@/i18n/sentence-parts"

const seconds = (n: number) => `${n} 秒`
const minutes = (n: number) => `${n} 分钟`
const words = (list: string[]) => joinWords(list, "、", "、")
const duration = (value: string | undefined) => durationOf(value, seconds, minutes)

const runTail = (p: P) =>
  `${p.output ? `结束时输出：“${p.output}”。` : ""}${p.ownerMessage ? `负责运行的 ${p.ownerKind ?? "控制器"} 记录：“${p.ownerMessage}”。` : ""}`

export const serverZhCn = {
  "sentence.diagnosis.crashLoop.why.backOff": (p: P) =>
    `容器已重启 ${p.restarts ?? ""} 次。集群每次都会重启容器，重试间隔会越来越长，默认最长 5 分钟。`,
  "sentence.diagnosis.crashLoop.why.exitsZero": (p: P) =>
    `服务应该持续运行。程序一退出，集群就会重启服务，即使程序正常退出也一样。目前已重启 ${p.restarts ?? ""} 次。`,
  "sentence.diagnosis.runFailed.why.exitCode": (p: P) =>
    `程序的退出码不是 0，就算运行失败。这次的退出码是 ${p.exitCode ?? ""}。${runTail(p)}`,
  "sentence.diagnosis.runFailed.why.gaveUp": (p: P) =>
    `${!p.backoffLimit || p.backoffLimit === "none" ? `这项任务重试后已放弃，最后一次的退出码是 ${p.exitCode ?? ""}。` : `${p.backoffLimit === "0" ? `这项任务失败后不会重试，这次的退出码是 ${p.exitCode ?? ""}。` : `这项任务已放弃：运行失败时会重试 ${p.backoffLimit ?? ""} 次，最后一次的退出码也是 ${p.exitCode ?? ""}。`}`}${runTail(p)}`,
  "sentence.diagnosis.outOfMemory.why.limit": (p: P) =>
    `每个副本最多只能使用 ${p.limit ?? ""} 内存，达到上限时系统会直接终止程序，程序来不及处理。`,
  "sentence.diagnosis.outOfMemory.why.noLimit": () =>
    "没有内存上限时，程序可持续占用内存。服务器内存不足时，系统会终止占用内存最多的程序。",
  "sentence.diagnosis.imagePull.why": () =>
    "集群要先下载镜像才能启动容器。下载失败时会反复重试，重试间隔越来越长。",
  "sentence.diagnosis.probeFailure.why.liveness": (p: P) =>
    `${!p.period || p.period === "none" ? "就绪检查连续失败几次后，集群就会重启容器。".replace("就绪检查", "存活检查") : `${p.periodDefault === "true" ? `${p.thresholdDefault === "true" ? `默认情况下，集群每 ${duration(p.period)}检查一次。连续失败 ${p.threshold ?? ""} 次，也就是约 ${duration(p.total)}后，集群就会重启容器。` : `集群每 ${duration(p.period)}检查一次。连续失败 ${p.threshold ?? ""} 次，也就是约 ${duration(p.total)}后，集群就会重启容器。默认检查间隔为 ${duration(p.period)}。`}` : `集群每 ${duration(p.period)}检查一次。连续失败 ${p.threshold ?? ""} 次，也就是约 ${duration(p.total)}后，集群就会重启容器。${p.thresholdDefault === "true" ? `失败次数阈值默认为 ${p.threshold ?? ""} 次。` : ""}`}`}`,
  "sentence.diagnosis.probeFailure.why.readiness": (p: P) =>
    `${!p.period || p.period === "none" ? "就绪检查失败期间，容器不会从私有地址收到流量。" : `${p.periodDefault === "true" ? `${p.thresholdDefault === "true" ? `默认情况下，集群每 ${duration(p.period)}检查一次。连续失败 ${p.threshold ?? ""} 次，也就是约 ${duration(p.total)}后，容器就不会从私有地址收到流量，直到检查再次通过。` : `集群每 ${duration(p.period)}检查一次。连续失败 ${p.threshold ?? ""} 次，也就是约 ${duration(p.total)}后，容器就不会从私有地址收到流量，直到检查再次通过。默认检查间隔为 ${duration(p.period)}。`}` : `集群每 ${duration(p.period)}检查一次。连续失败 ${p.threshold ?? ""} 次，也就是约 ${duration(p.total)}后，容器就不会从私有地址收到流量，直到检查再次通过。${p.thresholdDefault === "true" ? `失败次数阈值默认为 ${p.threshold ?? ""} 次。` : ""}`}`}`,
  "sentence.diagnosis.probeFailure.why.startup": (p: P) => {
    if (!p.period || p.period === "none")
      return "其他检查会等启动检查通过。没有在时限内通过时，集群会重启容器。"
    const main = `容器有 ${p.threshold ?? ""} \xD7 ${duration(p.period)}（${duration(p.total)}）可以通过启动检查，超过时集群会重启容器。`
    if (p.periodDefault === "true" && p.thresholdDefault === "true") return `默认情况下，${main}`
    if (p.periodDefault === "true") return `${main}默认是每 ${duration(p.period)}检查一次。`
    return `${main}${p.thresholdDefault === "true" ? `默认是 ${p.threshold ?? ""} 次。` : ""}`
  },
  "sentence.diagnosis.configMissing.cause.object": (p: P) =>
    `${p.container ?? ""} 无法启动：${p.object === "Secret" ? `机密变量 ${p.name ?? ""}` : `配置文件 ${p.name ?? ""}`} 不存在。`,
  "sentence.diagnosis.configMissing.cause.key": (p: P) =>
    `${p.container ?? ""} 无法启动：${p.object === "Secret" ? `机密变量 ${p.name ?? ""}` : `配置文件 ${p.name ?? ""}`} 中没有 ${p.key ?? ""}。`,
  "sentence.diagnosis.configMissing.cause.unknown": (p: P) =>
    `${p.container ?? ""} 无法启动：缺少要读取的机密变量或配置文件。`,
  "sentence.diagnosis.configMissing.cause.volume": (p: P) =>
    `${!p.container || p.container === "none" ? `副本 ${p.pod ?? ""}` : `${p.container ?? ""}`} 无法启动：挂载 ${p.volume ?? ""} 来自 ${p.object === "Secret" ? `机密变量 ${p.name ?? ""}` : `配置文件 ${p.name ?? ""}`}，但项目中找不到。`,
  "sentence.diagnosis.configMissing.why": () =>
    "容器要读取的机密变量和配置文件，以及容器指定的键，都存在后，集群才会启动容器。",
  "sentence.diagnosis.configMissing.why.volume": () =>
    "集群会先完成所有挂载，再启动副本的容器。机密变量或配置文件如果不存在，就无法挂载，容器会一直等待。",
  "sentence.diagnosis.configMissing.fix.object": (p: P) =>
    `在项目中添加 ${p.object === "Secret" ? `机密变量 ${p.name ?? ""}` : `配置文件 ${p.name ?? ""}`}，或让容器不再读取。`,
  "sentence.diagnosis.configMissing.fix.key": (p: P) =>
    `在 ${p.object === "Secret" ? `机密变量 ${p.name ?? ""}` : `配置文件 ${p.name ?? ""}`} 加上 ${p.key ?? ""}，或让容器不再读取。`,
  "sentence.diagnosis.configMissing.fix.unknown": () =>
    "副本的事件会说明缺少什么。补上缺少的项目，或让容器不再读取。",
  "sentence.diagnosis.configMissing.fix.volume": (p: P) =>
    `在项目中添加 ${p.object === "Secret" ? `机密变量 ${p.name ?? ""}` : `配置文件 ${p.name ?? ""}`}，或移除挂载 ${p.volume ?? ""}。`,
  "sentence.diagnosis.unschedulable.cause.cpu": (p: P) =>
    `${p.service ?? ""} 正在等待可用资源：所有服务器的可用 CPU 都不足。`,
  "sentence.diagnosis.unschedulable.cause.memory": (p: P) =>
    `${p.service ?? ""} 正在等待可用资源：所有服务器的可用内存都不足。`,
  "sentence.diagnosis.unschedulable.cause.placement": (p: P) =>
    `${p.service ?? ""} 正在等待允许该服务运行的服务器。`,
  "sentence.diagnosis.unschedulable.cause.other": (p: P) =>
    `${p.service ?? ""} 正在等待可以运行的服务器。`,
  "sentence.diagnosis.unschedulable.why": (p: P) =>
    `服务器的可用资源必须达到副本的预留量，才能运行副本。集群的说明：${p.message ?? ""}`,
  "sentence.diagnosis.unschedulable.cause.claimMissing": (p: P) =>
    `${p.service ?? ""} 无法启动，因为找不到要挂载的磁盘 ${p.claim ?? ""}。`,
  "sentence.diagnosis.unschedulable.cause.claimUnbound": (p: P) =>
    `${p.service ?? ""} 无法启动，因为磁盘还没就绪。`,
  "sentence.diagnosis.unschedulable.whyClaim": (p: P) =>
    `磁盘就绪后，副本才能启动。集群的说明：${p.message ?? ""}`,
  "sentence.diagnosis.unschedulable.fix.claimMissing": (p: P) =>
    `创建名为 ${p.claim ?? ""} 的磁盘，或让服务改用现有的磁盘。`,
  "sentence.diagnosis.unschedulable.fix.claimUnbound": () =>
    "磁盘的事件会说明为什么还没分配到存储空间。常见原因是集群没有默认的存储类。",
  "sentence.diagnosis.unschedulable.fix.cpu": () => "减少预留的 CPU、减少副本数，或添加服务器。",
  "sentence.diagnosis.unschedulable.fix.memory": () => "减少预留的内存、减少副本数，或添加服务器。",
  "sentence.diagnosis.unschedulable.fix.placement": () =>
    "检查服务能在哪些服务器上运行（node selector、affinity、tolerations）。",
  "sentence.diagnosis.unschedulable.fix.other": () => "副本的事件中有调度器的完整响应。",
  "sentence.diagnosis.quotaBlocked.cause": (p: P) =>
    `${p.service ?? ""} 无法再启动更多副本：已达到项目用量上限 ${p.quota ?? ""}。`,
  "sentence.diagnosis.quotaBlocked.why": (p: P) =>
    `项目用量上限 ${p.quota ?? ""} 限制所有服务加起来能预留的量，超过时集群会拒绝新的副本。`,
  "sentence.diagnosis.quotaBlocked.fix": () =>
    "减少副本数、调低每个副本的预留量，或请联系集群管理员调高上限。",
  "sentence.diagnosis.podSecurity.cause.runsAsRoot": (p: P) =>
    `${p.container ?? ""} 无法启动：镜像以 root 运行，但服务的安全性设为“严格”。`,
  "sentence.diagnosis.podSecurity.cause.nonNumericUser": (p: P) =>
    `${p.container ?? ""} 无法启动。服务的安全性设为“严格”，但镜像用名称指定用户，集群无法确认用户不是 root。`,
  "sentence.diagnosis.podSecurity.cause.refused": (p: P) =>
    `${p.service ?? ""} 无法启动副本：不符合项目的 Pod Security 等级 ${p.level ?? ""}。`,
  "sentence.diagnosis.podSecurity.why.runAsNonRoot": () =>
    "“严格”安全性要求集群不以 root 启动容器。集群会检查镜像运行的用户，遇到 root 或无法检查的用户就拒绝启动。",
  "sentence.diagnosis.podSecurity.why.refused": (p: P) =>
    `集群会拒绝不符合项目 ${p.level ?? ""} 等级的副本：${p.breaks ?? ""}。`,
  "sentence.diagnosis.podSecurity.fix.compatible": () =>
    "在服务设置中把安全性改为“兼容”。若要保持“严格”，可改用不需要 root 的镜像，例如用 nginxinc/nginx-unprivileged 替代 nginx，或在 Dockerfile 中用数字指定用户，例如 USER 1000。",
  "sentence.diagnosis.podSecurity.fix.numericUser": () =>
    "在镜像中用数字指定用户，例如用 USER 101 替换 USER nginx。也可以在服务设置中把安全性设为“兼容”。",
  "sentence.diagnosis.podSecurity.fix.strict": () =>
    "项目只允许安全性设为“严格”的服务。在服务设置中把安全性设为“严格”，或请联系集群管理员把项目的 Pod Security 等级设为 baseline。",
  "sentence.diagnosis.podSecurity.fix.privileged": (p: P) =>
    `服务有些设置不符合项目的 ${p.level ?? ""} 等级。移除这些设置，或请联系集群管理员放宽限制。`,
  "sentence.diagnosis.unreachable.cause.noService": (p: P) =>
    `集群中的其他服务无法通过私有地址连接到 ${p.service ?? ""}，因为还没有私有地址（Service）。`,
  "sentence.diagnosis.unreachable.cause.targetPort": (p: P) =>
    `${p.endpoint ?? ""} 把流量转发到端口 ${p.targetPort ?? ""}，但 ${p.service ?? ""} 的容器没有声明这个端口${!p.ports || p.ports === "none" ? "" : `，声明的是 ${p.ports ?? ""}`}。`,
  "sentence.diagnosis.routeNotAccepted.cause": (p: P) =>
    `发往 ${p.route ?? ""} 域名的请求无法到达 ${p.service ?? ""}：流量入口报告 ${p.condition ?? ""} ${p.reason ?? ""}。`,
  "sentence.diagnosis.unreachable.why.noService": (p: P) =>
    `${!p.from || p.from === "none" ? `路由以名称 ${!p.endpoint || p.endpoint === "none" ? `${p.service ?? ""}` : `${p.endpoint ?? ""}`} 转发流量，但只有同名的私有地址（Service）才能接收。` : `${p.from ?? ""} 以名称 ${p.service ?? ""} 转发流量，但只有同名的私有地址（Service）才能接收。`}`,
  "sentence.diagnosis.unreachable.why.targetPort": () =>
    "私有地址会转发到自己指定的端口。用名称指定时，必须是容器声明的端口。",
  "sentence.diagnosis.routeNotAccepted.why": () =>
    "域名的流量入口必须接受这条路由，并找到路由指定的地址，请求才会通过。",
  "sentence.diagnosis.unreachable.fix.noService": () =>
    "添加私有地址（Service），让其他服务或域名可以把流量转发到这个服务。",
  "sentence.diagnosis.unreachable.fix.targetPort": () => "让私有地址指向容器声明的端口。",
  "sentence.diagnosis.routeNotAccepted.fix": () =>
    "检查路由的流量入口和路由指向的地址，路由的状态会指出问题出在哪一个。",
  "sentence.diagnosis.unexplained.cause.waiting": (p: P) =>
    `${p.stuck === "true" ? `${p.service ?? ""} 的部署卡住了：新副本 ${p.pod ?? ""} 正在等待（${p.reason ?? ""}）。` : `${p.pod ?? ""} 未在运行：${p.container ?? ""} 正在等待（${p.reason ?? ""}）。`}`,
  "sentence.diagnosis.unexplained.cause.terminated": (p: P) =>
    `${p.stuck === "true" ? `${p.service ?? ""} 的部署卡住了：新副本 ${p.pod ?? ""} 已停止（${p.reason ?? ""}）。` : `${p.pod ?? ""} 未在运行：${p.container ?? ""} 已停止（${p.reason ?? ""}）。`}`,
  "sentence.diagnosis.unexplained.cause.pending": (p: P) =>
    `${p.stuck === "true" ? `${p.service ?? ""} 的部署卡住了：新副本 ${p.pod ?? ""} 尚未启动（Pending）。` : `${p.pod ?? ""} 尚未启动（Pending）。`}`,
  "sentence.diagnosis.unexplained.cause.notReady": (p: P) =>
    `${p.stuck === "true" ? `${p.service ?? ""} 的部署卡住了：新副本 ${p.pod ?? ""} ${!p.check || p.check === "none" ? `正在运行，但尚未就绪` : `正在运行，但没有通过就绪检查（${p.check ?? ""}）`}。` : `${p.pod ?? ""} ${!p.check || p.check === "none" ? `正在运行，但尚未就绪` : `正在运行，但没有通过就绪检查（${p.check ?? ""}）`}。`}`,
  "sentence.diagnosis.unexplained.cause.phase": (p: P) =>
    `${p.stuck === "true" ? `${p.service ?? ""} 的部署卡住了：新副本 ${p.pod ?? ""} 的状态是 ${p.phase ?? ""}。` : `${p.pod ?? ""} 的状态是 ${p.phase ?? ""}。`}`,
  "sentence.diagnosis.unexplained.cause.none": (p: P) =>
    `${p.stuck === "true" ? `${p.service ?? ""} 的部署卡住了。` : `${!p.reason || p.reason === "none" ? `${p.service ?? ""} 异常。` : `${p.service ?? ""} 异常（${p.reason ?? ""}）。`}`}`,
  "sentence.diagnosis.unexplained.why.event": (p: P) =>
    `最新的事件：${p.event ?? ""}，“${p.note ?? ""}”。${!p.serving || p.serving === "none" ? `` : p.serving === "0" ? `` : `上一个版本的 ${p.serving ?? ""} 个副本仍在提供服务。`}`,
  "sentence.diagnosis.unexplained.why.noEvent": (p: P) =>
    `集群没有相关的事件。${!p.serving || p.serving === "none" ? `` : p.serving === "0" ? `` : `上一个版本的 ${p.serving ?? ""} 个副本仍在提供服务。`}`,
  "sentence.diagnosis.unexplained.why.jobFailed": (p: P) =>
    `这项任务已失败：${p.reason ?? ""}${p.message ? `，“${p.message}”` : ""}。${p.ownerMessage ? `负责运行的 ${p.ownerKind ?? "控制器"} 记录：“${p.ownerMessage}”。` : ""}${p.event ? `最新的事件：${p.event}，“${p.note ?? ""}”。` : ""}`,
  "sentence.diagnosis.unexplained.fix.multiAttach": (p: P) =>
    `确认哪个副本和哪台服务器还在使用 ${p.service ?? ""} 的磁盘。等磁盘安全分离后重试。`,
  "sentence.diagnosis.unexplained.fix.outOfMemory": () =>
    "调高内存上限。“用量”会显示用量与上限的差距。上限不会提前预留内存，所以服务器的可用内存至少要达到上限。",
  "sentence.diagnosis.unexplained.fix.evictedDisk": () =>
    "服务器的磁盘空间不足，停止了这个副本。新副本会自动启动。旧副本写在磁盘以外的数据不会保留。把数据存到磁盘并控制日志大小，或请联系集群管理员清理服务器的磁盘空间。",
  "sentence.diagnosis.unexplained.fix.evictedMemory": () =>
    "服务器的内存不足，先停止了这个副本。把内存预留量设得接近实际用量，这个副本就会排到最后才停止。即使副本空闲，预留的内存也不会让给其他副本。",
  "sentence.diagnosis.unexplained.fix.evicted": () =>
    "服务器资源不足，停止了这个副本。新副本会自动启动。停止的副本会在事件中显示哪种资源不足。",
  "sentence.diagnosis.unexplained.fix.waiting": (p: P) =>
    `查看副本 ${p.pod ?? ""} 的事件，确认服务器在等什么。`,
  "sentence.diagnosis.unexplained.fix.terminated": (p: P) =>
    `从 ${p.pod ?? ""} 的日志和事件找出停止的原因。`,
  "sentence.diagnosis.unexplained.fix.pending": (p: P) =>
    `查看副本 ${p.pod ?? ""} 的事件，确认为什么还没调度或启动。`,
  "sentence.diagnosis.unexplained.fix.notReady": (p: P) =>
    `确认应用在就绪检查查看的位置有响应，并查看 ${p.pod ?? ""} 的日志。`,
  "sentence.diagnosis.unexplained.fix.phase": (p: P) => `查看 ${p.pod ?? ""} 的事件和日志。`,
  "sentence.diagnosis.unexplained.fix.none": (p: P) => `查看 ${p.service ?? ""} 的事件。`,
  "sentence.diagnosis.unexplained.fix.jobFailed": () => "按上方信息排除问题，再重新运行任务。",
  "sentence.diagnosis.unexplained.cause.replicaFailure": (p: P) =>
    `集群无法创建 ${p.service ?? ""} 的副本。`,
  "sentence.diagnosis.unexplained.why.replicaFailure": (p: P) => `集群报告：“${p.message ?? ""}”。`,
  "sentence.diagnosis.unexplained.fix.replicaFailure": () =>
    "按信息排除问题。集群会自动重试，不需要重启服务。",
  "sentence.diagnosis.wrongPort.cause": (p: P) =>
    `${p.container ?? ""} 没有监听端口 ${p.port ?? ""}。`,
  "sentence.diagnosis.wrongPort.why": (p: P) =>
    `Zeabur 开源版把 PORT 设为 ${p.port ?? ""}，也会检查这个端口。连接一直被拒绝，已经超过一分钟。`,
  "sentence.diagnosis.wrongPort.fix.none": () =>
    "让应用读取 PORT，或改用实际监听的端口。日志通常会显示监听的端口。如果只监听 127.0.0.1，改为监听 0.0.0.0。",
  "sentence.diagnosis.wrongPort.fix.declared": (p: P) =>
    `镜像声明的端口是 ${p.to ?? ""}。改用这个端口，或让应用读取 PORT。如果只监听 127.0.0.1，改为监听 0.0.0.0。`,
  "sentence.diagnosis.buildFailed.cause": (p: P) =>
    p.serving === "true"
      ? `${p.service ?? ""} 最新的构建失败，上一个版本仍在运行。`
      : `${p.service ?? ""} 构建失败。`,
  "sentence.diagnosis.buildFailed.why.deployKey": () => "Git 主机不接受部署密钥。",
  "sentence.diagnosis.buildFailed.why.token": () => "Git 主机不接受访问令牌。",
  "sentence.diagnosis.buildFailed.why.outOfMemory": () => "构建时内存不足。",
  "sentence.diagnosis.buildFailed.why.message": (p: P) => `构建工具报告：“${p.message ?? ""}”。`,
  "sentence.diagnosis.buildFailed.why.none": () => "构建工具没有说明原因。",
  "sentence.diagnosis.buildFailed.fix.deployKey": () =>
    "把密钥添加到仓库的部署密钥，不要授予写入权限。",
  "sentence.diagnosis.buildFailed.fix.token": () => "确认令牌仍能读取仓库。",
  "sentence.diagnosis.buildFailed.fix.outOfMemory": () =>
    "调高这个项目的构建内存，或缩小构建的内容。",
  "sentence.diagnosis.buildFailed.fix.steps": () => "打开构建，查看是哪个步骤失败。",
  "sentence.diagnosis.domain.cause.missing": (p: P) => `${p.address ?? ""} 没有 DNS 记录。`,
  "sentence.diagnosis.domain.cause.elsewhere": (p: P) =>
    `${p.address ?? ""} 指向 ${p.resolved ?? ""}，没有指向这个集群。`,
  "sentence.diagnosis.domain.cause.readAsAddress": (p: P) =>
    `${p.address ?? ""} 指向 ${p.resolved ?? ""}，没有指向这个集群。`,
  "sentence.diagnosis.domain.why.missing": () => "浏览器要先从 DNS 查到服务器的地址，才能连接。",
  "sentence.diagnosis.domain.why.elsewhere": () => "如果前面有 CDN 或代理，这是正常的。",
  "sentence.diagnosis.domain.why.readAsAddress": () =>
    "sslip.io 把地址前面的数字也读成地址的一部分。",
  "sentence.diagnosis.domain.fix.missing": (p: P) =>
    p.records
      ? `到 DNS 服务商添加这条记录：${p.records}`
      : "请联系集群管理员确认集群的入口地址，再到 DNS 服务商添加记录。",
  "sentence.diagnosis.domain.fix.elsewhere": (p: P) =>
    p.records
      ? `如果没有使用 CDN 或代理，把记录改为：${p.records}`
      : "如果没有使用 CDN 或代理，把记录改为集群的入口地址。",
  "sentence.diagnosis.domain.fix.readAsAddress": () =>
    "让名称以英文字母结尾，或把地址中的点换成 -，例如 203-0-113-7。",
  "sentence.diagnosis.crashLoop.cause.exitCode": (p: P) => `${p.container ?? ""} 反复崩溃、重启。`,
  "sentence.diagnosis.crashLoop.cause.exitsZero": (p: P) =>
    `${p.container ?? ""} 反复正常退出后又重启。`,
  "sentence.diagnosis.crashLoop.cause.notExecutable": (p: P) =>
    `${p.container ?? ""} 无法运行命令：文件不可执行。`,
  "sentence.diagnosis.crashLoop.cause.commandNotFound": (p: P) =>
    `${p.container ?? ""} 无法运行命令：镜像中没有这个命令。`,
  "sentence.diagnosis.crashLoop.cause.killed": (p: P) =>
    `${p.container ?? ""} 反复被强制终止、重启。`,
  "sentence.diagnosis.crashLoop.cause.terminated": (p: P) =>
    `${p.container ?? ""} 反复收到停止请求后重启。`,
  "sentence.diagnosis.crashLoop.fix.exitsZero": () =>
    "服务必须持续运行。只需要运行一次的程序，改用批处理任务（Job）。",
  "sentence.diagnosis.crashLoop.fix.command": () => "检查镜像的 entrypoint、command 与 args。",
  "sentence.diagnosis.crashLoop.fix.killed": () => "容器是被强制终止的：检查内存用量与存活检查。",
  "sentence.diagnosis.crashLoop.fix.terminated": () => "检查存活检查，以及是什么让程序停止。",
  "sentence.diagnosis.crashLoop.fix.logs": () => "错误信息在重启前那次运行的日志中。",
  "sentence.diagnosis.runFailed.fix.logs": () => "错误信息在失败那次运行的日志中。",
  "sentence.diagnosis.runFailed.cause.exitCode": (p: P) => `${p.container ?? ""} 上一次运行失败。`,
  "sentence.diagnosis.runFailed.cause.exitsZero": (p: P) =>
    `${p.container ?? ""} 上一次运行意外结束。`,
  "sentence.diagnosis.runFailed.cause.notExecutable": (p: P) =>
    `${p.container ?? ""} 上一次运行无法启动命令：文件不可执行。`,
  "sentence.diagnosis.runFailed.cause.commandNotFound": (p: P) =>
    `${p.container ?? ""} 上一次运行在镜像中找不到命令。`,
  "sentence.diagnosis.runFailed.cause.killed": (p: P) =>
    `${p.container ?? ""} 上一次运行被强制终止。`,
  "sentence.diagnosis.runFailed.cause.terminated": (p: P) =>
    `${p.container ?? ""} 上一次运行收到停止请求而结束。`,
  "sentence.diagnosis.outOfMemory.cause.limit": (p: P) =>
    `${p.container ?? ""} 内存用尽，已被系统终止。`,
  "sentence.diagnosis.outOfMemory.cause.noLimit": (p: P) =>
    `服务器的内存不足，系统终止了 ${p.container ?? ""}。`,
  "sentence.diagnosis.outOfMemory.fix.limit": (p: P) =>
    `把内存上限调高${p.limit ? `到超过 ${p.limit}` : ""}。“用量”会显示用量与上限的差距。上限不会提前预留内存，所以服务器的可用内存至少要达到上限。`,
  "sentence.diagnosis.outOfMemory.fix.noLimit": () => "按实际用量设置内存的预留量与上限。",
  "sentence.diagnosis.imagePull.cause.notFound": (p: P) =>
    `${p.container ?? ""} 无法下载镜像 ${p.image ?? ""}：镜像仓库没有这个镜像。`,
  "sentence.diagnosis.imagePull.cause.unauthorized": (p: P) =>
    `${p.container ?? ""} 无法下载镜像：镜像仓库拒绝了登录信息。`,
  "sentence.diagnosis.imagePull.cause.rateLimited": (p: P) =>
    `${p.container ?? ""} 无法下载镜像，因为镜像仓库限制了请求频率。`,
  "sentence.diagnosis.imagePull.cause.unreachable": (p: P) =>
    `${p.container ?? ""} 无法下载镜像：无法连接镜像仓库。`,
  "sentence.diagnosis.imagePull.cause.invalidName": (p: P) =>
    `${p.container ?? ""} 的镜像名称 ${p.image ?? ""} 有误。`,
  "sentence.diagnosis.imagePull.cause.unknown": (p: P) =>
    `${p.container ?? ""} 无法下载镜像 ${p.image ?? ""}。`,
  "sentence.diagnosis.imagePull.fix.notFound": () => "确认镜像的名称与版本标签。",
  "sentence.diagnosis.imagePull.fix.unauthorized": () =>
    "在服务的镜像设置中，添加或修改镜像仓库的登录信息。",
  "sentence.diagnosis.imagePull.fix.rateLimited": () => "登录镜像仓库，或改用镜像站。",
  "sentence.diagnosis.imagePull.fix.unreachable": () => "检查服务器的网络与 DNS。",
  "sentence.diagnosis.imagePull.fix.invalidName": () => "修正镜像名称。",
  "sentence.diagnosis.imagePull.fix.unknown": () => "副本的事件中有镜像仓库的响应。",
  "sentence.diagnosis.probeFailure.cause.liveness": (p: P) =>
    `${p.container ?? ""} 的存活检查失败 ${p.count ?? ""} 次${!p.output || p.output === "none" ? `。` : `：${p.output ?? ""}`}`,
  "sentence.diagnosis.probeFailure.cause.readiness": (p: P) =>
    `${p.container ?? ""} 的就绪检查失败 ${p.count ?? ""} 次${!p.output || p.output === "none" ? `。` : `：${p.output ?? ""}`}`,
  "sentence.diagnosis.probeFailure.cause.startup": (p: P) =>
    `${p.container ?? ""} 没有在时限内完成启动。`,
  "sentence.diagnosis.probeFailure.fix.liveness": () =>
    "到健康检查确认存活检查的路径、端口与时间设置。",
  "sentence.diagnosis.probeFailure.fix.readiness": () =>
    "到健康检查确认就绪检查的路径、端口与时间设置。",
  "sentence.diagnosis.probeFailure.fix.startup": () =>
    "如果只是启动较慢，到健康检查放宽时限；如果早该完成启动，日志会说明原因。",
  "sentence.gap.denominator": (p: P) =>
    `HPA ${p.name ?? ""} 计算 ${p.target ?? ""} 使用率时需要资源请求量。检查运行中 Pod 的 ${p.missing ?? ""}。`,
  "sentence.gap.metric": (p: P) =>
    `HPA ${p.name ?? ""} 无法读取扩缩指标（${p.reason ?? ""}）。检查指标来源和 HPA 事件。`,
  "sentence.gap.capped": (p: P) =>
    `HPA ${p.name ?? ""} 需要的副本数超过上限 ${p.max ?? ""}。调高上限前请先确认集群容量。`,
  "sentence.gap.conflict": (p: P) =>
    `多个 HPA 都以 ${p.name ?? ""} 为目标（${p.autoscalers ?? ""}）。选一个负责调整副本数。`,
  "sentence.gap.budget": (p: P) =>
    `${p.count ?? ""} 个副本正常，但中断预算 ${p.name ?? ""} 不允许驱逐任何副本。排空服务器（drain）前，先确认可用性要求。`,
  "sentence.gap.overlap": (p: P) =>
    `副本 ${p.name ?? ""} 同时匹配多个中断预算（PodDisruptionBudget）：${p.budgets ?? ""}。维护前先检查各自的选择条件。`,
  "sentence.gap.unmatched": (p: P) =>
    `Service ${p.name ?? ""} 选不到任何 Pod 或工作负载模板。核对标签是否符合 ${p.selector ?? ""}。`,
  "sentence.gap.backendMissing": (p: P) =>
    `Ingress ${p.name ?? ""} 指向不存在的 Service ${p.backend ?? ""}。核对这个 Namespace 的后端名称。`,
  "sentence.gap.backendPort": (p: P) =>
    `Ingress ${p.name ?? ""} 指定的 ${p.port ?? ""} 不在 Service ${p.backend ?? ""} 的端口列表里。核对名称或编号。`,
  "sentence.gap.governing": (p: P) =>
    `StatefulSet ${p.name ?? ""} 指定的 Service ${p.backend ?? ""} 不存在。检查 serviceName 和副本的 DNS 记录。`,
  "sentence.gap.envConfig": (p: P) =>
    `${p.name ?? ""} 将 ConfigMap 中的值设为环境变量（${p.refs ?? ""}）。修改这些值后，重启受影响的容器。`,
  "sentence.gap.mountConfig": (p: P) =>
    `${p.name ?? ""} 用 subPath 挂载来自 ConfigMap 的文件（${p.refs ?? ""}）。重建 Pod 以更新挂载的文件。`,
  "sentence.gap.rolloutVolume": (p: P) =>
    `${p.name ?? ""} 滚动更新时，两个 Pod 可能同时需要 ${p.claim ?? ""}（${p.mode ?? ""}）。检查调度位置。ReadWriteOnce 只允许在同一台服务器上共享。ReadWriteOncePod 只允许一个 Pod 使用。`,
  "sentence.gap.binding": (p: P) =>
    `${p.name ?? ""} 用 nodeName 直接指定服务器 ${p.node ?? ""}，跳过了尚未绑定的磁盘声明 ${p.claim ?? ""} 所需的调度步骤。改用 nodeSelector，让调度器能触发绑定。`,
  "sentence.gap.schedule": (p: P) =>
    `CronJob ${p.name ?? ""} 只允许延迟 ${p.seconds ?? ""} 秒启动，控制器可能错过。建议将期限调到至少 10 秒。`,
  "sentence.gap.paused": (p: P) =>
    `Deployment ${p.name ?? ""} 已暂停，更新的副本数尚未达到 ${p.desired ?? ""}。准备好后请恢复部署。`,
  "sentence.gap.probePort": (p: P) =>
    `${p.name ?? ""} 的健康检查用了所属容器未声明的端口名称（${p.ports ?? ""}）。核对各容器 ports 字段中的名称。`,
  "sentence.gap.lost": (p: P) =>
    `磁盘声明（PVC）${p.name ?? ""} 已失去原来绑定的磁盘。更换声明前，先确认磁盘和备份的状态。`,
  "sentence.gap.dnsEgress": (p: P) =>
    `出站网络策略阻止了 ${p.name ?? ""} 连接集群的标准 DNS 服务器。确认实际使用的 DNS 服务器及其 UDP 和 TCP 端口。`,
  "sentence.gap.resourceLimits.none": (p: P) =>
    `${p.container ?? ""} 没有设置 CPU 或内存的预留量或用量上限。`,
  "sentence.gap.resourceLimits.partial": (p: P) =>
    `${p.container ?? ""} 没有设置 ${words(items(p.missing))}。`,
  "sentence.gap.healthChecks.none": (p: P) =>
    `${p.container ?? ""} 没有就绪检查，未就绪时也可能收到流量。`,
  "sentence.gap.healthChecks.livenessOnly": (p: P) =>
    `${p.container ?? ""} 有存活检查，但没有就绪检查。`,
  "sentence.gap.ingressToHttpRoute.retired": (p: P) =>
    `Ingress ${p.ingress ?? ""} 使用 ${p.class ?? ""}，这个类别的控制器已停止维护。`,
  "sentence.gap.networkPolicyNotEnforced": (p: P) =>
    `集群不会执行连接规则（NetworkPolicy），所以项目 ${p.namespace ?? ""} 没有隔离。请联系集群管理员，让集群执行这类规则。`,
  "sentence.gap.projectWithoutNetworkPolicy": (p: P) =>
    `项目 ${p.namespace ?? ""} 没有 NetworkPolicy ${p.policy ?? ""}，集群中任何副本都能连接到这个项目的服务。`,
  "sentence.gap.podSecurityWarn": (p: P) =>
    `项目 ${p.namespace ?? ""} 没有 Pod Security 的 warn 标签，无法指出哪些服务达不到“严格”。`,
  "sentence.gap.storeOpen": (p: P) =>
    `集群中任何副本都能连接到 ${p.namespace ?? ""} 的 ${p.service ?? ""}，读取其中每个项目的历史数据。`,
  "sentence.gap.retiredIngressController": (p: P) =>
    `IngressClass ${p.class ?? ""} 的控制器 ${p.controller ?? ""} 已停止维护。`,
  "sentence.gap.danglingRoute.noService": (p: P) =>
    `${p.kind ?? ""} ${p.route ?? ""} 指定的 Service ${words(items(p.services))} 不在这个项目中。`,
  "sentence.gap.danglingRoute.noGateway": (p: P) =>
    `HTTPRoute ${p.route ?? ""} 指定的 Gateway ${words(items(p.gateways))} 不存在。`,
  "sentence.gap.danglingRoute.noParent": (p: P) =>
    `HTTPRoute ${p.route ?? ""} 没有指定 Gateway，所以收不到任何流量。`,
  "sentence.gap.danglingRoute.notAccepted": (p: P) =>
    `没有任何 Gateway 接受 HTTPRoute ${p.route ?? ""}${!p.reason || p.reason === "none" ? `` : `（${p.reason ?? ""}）`}，所以收不到任何流量。`,
  "sentence.gap.blockedConnection": (p: P) =>
    `${p.at === "egress" ? `${p.from ?? ""} 的环境变量指向 ${p.to ?? ""}，但 ${p.from ?? ""} 的 NetworkPolicy 不允许连出。` : p.at === "both" ? `${p.from ?? ""} 的环境变量指向 ${p.to ?? ""}，但两端的 NetworkPolicy 都拦截了这条连接。` : `${p.from ?? ""} 的环境变量指向 ${p.to ?? ""}，但 ${p.to ?? ""} 的 NetworkPolicy 不允许 ${p.from ?? ""} 连入。`}`,
  "sentence.gap.noNetworkPolicy": (p: P) =>
    `没有 NetworkPolicy 保护 ${words(items(p.services))}：集群中任何副本都能连接。NetworkPolicy 要集群的网络插件（CNI）支持才会生效。${!p.cuts || p.cuts === "none" ? `` : `隔离后也会拦截${items(p.cuts)[0] === "published" ? ` ` : ``}${words(items(p.cuts).flatMap((item) => (item === "otherNamespaces" ? [`来自其他 Namespace 的连接`] : item === "outside" ? [`连到集群外的连接`] : item === "published" ? [`NodePort 与 LoadBalancer 的流量`] : item === "connections" ? [`服务之间的一条连接`] : [])))}。`}`,
  "sentence.gap.volumeWithoutBackup": (p: P) => `磁盘 ${p.claim ?? ""} 没有备份计划。`,
  "sentence.gap.degradedVolume.degraded": (p: P) =>
    `磁盘 ${p.claim ?? ""} 设定保留 ${p.replicas ?? ""} 份数据副本，目前有 ${p.ready ?? ""} 份可用。`,
  "sentence.gap.degradedVolume.faulted": (p: P) =>
    `磁盘 ${p.claim ?? ""} 没有可用的数据副本，任何服务都无法挂载。`,
  "sentence.gap.databaseWithoutBackup": (p: P) => `数据库 ${p.database ?? ""} 没有定时备份。`,
  "sentence.diagnosis.componentDown.cause.ingressController": (p: P) =>
    `Ingress 控制器 ${p.workload ?? ""} 已停摆：没有任何就绪的副本。`,
  "sentence.diagnosis.componentDown.cause.certManager": (p: P) =>
    `cert-manager 已停摆：${p.workload ?? ""} 没有任何就绪的副本。`,
  "sentence.diagnosis.componentDown.cause.clusterDns": (p: P) =>
    `集群 DNS 已停摆：${p.workload ?? ""} 没有任何就绪的副本。`,
  "sentence.diagnosis.componentDown.cause.metricsServer": (p: P) =>
    `metrics-server 已停摆：${p.workload ?? ""} 没有任何就绪的副本。`,
  "sentence.diagnosis.componentDown.why.ingressController": (p: P) =>
    `Ingress 控制器负责把公开域名的请求送到对应的服务。控制器停摆时，${p.domains ?? ""} 个域名和 ${p.services ?? ""} 个服务收不到集群外部的请求。`,
  "sentence.diagnosis.componentDown.why.certManager": (p: P) =>
    `cert-manager 负责签发和续期域名的证书。cert-manager 停止运行时，${p.domains ?? ""} 个域名的证书无法签发或续期。浏览器会拒绝过期的证书。`,
  "sentence.diagnosis.componentDown.why.clusterDns": (p: P) =>
    `服务之间靠集群 DNS 按名称找到彼这个。DNS 停摆时，按名称连接其他服务的 ${p.services ?? ""} 个服务都会连接失败。`,
  "sentence.diagnosis.componentDown.why.metricsServer": () =>
    "metrics-server 负责测量每个副本的用量。metrics-server 停摆时，用量数据无法显示，自动扩缩容也会停止。",
  "sentence.diagnosis.componentDown.fix.ingressController": (p: P) =>
    `${p.workload ?? ""}${!p.namespace || p.namespace === "none" ? `` : `（${p.namespace ?? ""}）`}没有就绪的副本，从事件和日志找出原因。`,
  "sentence.diagnosis.componentDown.fix.certManager": (p: P) =>
    `${p.workload ?? ""}${!p.namespace || p.namespace === "none" ? `` : `（${p.namespace ?? ""}）`}没有就绪的副本，从事件和日志找出原因。`,
  "sentence.diagnosis.componentDown.fix.clusterDns": (p: P) =>
    `${p.workload ?? ""}${!p.namespace || p.namespace === "none" ? `` : `（${p.namespace ?? ""}）`}没有就绪的副本，从事件和日志找出原因。`,
  "sentence.diagnosis.componentDown.fix.metricsServer": (p: P) =>
    `${p.workload ?? ""}${!p.namespace || p.namespace === "none" ? `` : `（${p.namespace ?? ""}）`}没有就绪的副本，从事件和日志找出原因。`,
  "sentence.diagnosis.nodeSilent.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} 台服务器不再向集群报告状态。`
      : `服务器 ${p.node ?? ""} 不再向集群报告状态。`,
  "sentence.diagnosis.nodeSilent.why": () =>
    "服务器未就绪时不会再启动新的副本。宽限期（默认 5 分钟）过后，集群会移除服务器上的副本，让副本在其他服务器重新启动。",
  "sentence.diagnosis.nodeSilent.fix": (p: P) =>
    Number(p.nodes) > 1
      ? "检查这些服务器是否开机、网络是否正常、kubelet 是否在运行。无法恢复的服务器，先排空（drain）再更换。"
      : `检查服务器 ${p.node ?? ""} 是否开机、网络是否正常、kubelet 是否在运行。如果无法恢复，先排空（drain）再更换。`,
  "sentence.diagnosis.nodeNotReady.cause": (p: P) =>
    Number(p.nodes) > 1 ? `${p.nodes ?? ""} 台服务器未就绪。` : `服务器 ${p.node ?? ""} 未就绪。`,
  "sentence.diagnosis.nodeNotReady.why": () =>
    "服务器未就绪时不会再启动新的副本。宽限期（默认 5 分钟）过后，集群会移除服务器上的副本，让副本在其他服务器重新启动。",
  "sentence.diagnosis.nodeNotReady.fix": (p: P) =>
    Number(p.nodes) > 1
      ? "检查这些服务器是否开机、网络是否正常、kubelet 是否在运行。无法恢复的服务器，先排空（drain）再更换。"
      : `检查服务器 ${p.node ?? ""} 是否开机、网络是否正常、kubelet 是否在运行。如果无法恢复，先排空（drain）再更换。`,
  "sentence.diagnosis.nodeMemoryPressure.cause": (p: P) =>
    Number(p.nodes) > 1 ? `${p.nodes ?? ""} 台服务器内存不足。` : `${p.node ?? ""} 内存不足。`,
  "sentence.diagnosis.nodeMemoryPressure.why": () => "kubelet 正在停掉副本来释放内存。",
  "sentence.diagnosis.nodeMemoryPressure.fix": () => "停掉或限制最耗内存的服务，或给服务器加内存。",
  "sentence.diagnosis.nodeDiskPressure.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} 台服务器磁盘空间快用完了。`
      : `${p.node ?? ""} 磁盘空间快用完了。`,
  "sentence.diagnosis.nodeDiskPressure.why": () =>
    "kubelet 正在删除没用到的镜像并停掉副本来腾出空间，新的副本无法启动。",
  "sentence.diagnosis.nodeDiskPressure.fix": () =>
    "删除不需要的旧日志或服务磁盘，或扩大服务器本身的磁盘容量来腾出空间。",
  "sentence.diagnosis.nodePidPressure.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} 台服务器的进程数快到上限了。`
      : `${p.node ?? ""} 的进程数快到上限了。`,
  "sentence.diagnosis.nodePidPressure.why": () => "新的进程和副本可能无法启动。",
  "sentence.diagnosis.nodePidPressure.fix": () => "找出开了太多进程的服务，重启或加上限制。",
  "sentence.diagnosis.nodeNetworkUnavailable.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} 台服务器的副本网络无法使用。`
      : `${p.node ?? ""} 的副本网络无法使用。`,
  "sentence.diagnosis.nodeNetworkUnavailable.why": () => "上面的副本无法连接到其他副本或服务。",
  "sentence.diagnosis.nodeNetworkUnavailable.fix": () => "检查服务器上的网络插件。",
  "sentence.diagnosis.nodeMemoryFull.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} 台服务器内存快满了（最高 ${p.percent ?? ""}%）。`
      : `${p.node ?? ""} 的内存已用 ${p.percent ?? ""}%。`,
  "sentence.diagnosis.nodeMemoryFull.why": (p: P) =>
    p.severity === "fail"
      ? "服务随时可能因为内存不足而停止。"
      : "内存用满时，会停掉部分服务来腾出内存。",
  "sentence.diagnosis.nodeMemoryFull.fix": () =>
    "给最耗内存的服务设置内存上限、停掉用不到的服务，或加内存。",
  "sentence.diagnosis.nodeDiskFull.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} 台服务器磁盘快满了（最高 ${p.percent ?? ""}%）。`
      : `${p.node ?? ""} 的磁盘已用 ${p.percent ?? ""}%。`,
  "sentence.diagnosis.nodeDiskFull.why": (p: P) =>
    p.severity === "fail"
      ? "集群即将停掉副本来腾出空间。"
      : "到 90% 时，集群会开始停掉副本来腾出空间。",
  "sentence.diagnosis.nodeDiskFull.fix": () =>
    "删除不需要的旧日志或服务磁盘，或扩大服务器本身的磁盘容量。",
  "sentence.nodeIssue.notReady": () => "尚未就绪",
  "sentence.nodeIssue.memoryPressure": () => "内存不足",
  "sentence.nodeIssue.diskPressure": () => "磁盘空间快用完了",
  "sentence.nodeIssue.networkUnavailable": () => "副本没有网络",
  "sentence.nodeIssue.memoryFull": (p: P) =>
    Number(p.nodes) > 1 ? `内存最多已使用 ${p.percent ?? ""}%` : `内存已使用 ${p.percent ?? ""}%`,
  "sentence.nodeIssue.diskFull": (p: P) =>
    Number(p.nodes) > 1 ? `磁盘最多已使用 ${p.percent ?? ""}%` : `磁盘已使用 ${p.percent ?? ""}%`,
  "sentence.nodeIssue.pidPressure": () => "进程数快达到服务器上限",
  "sentence.nodeIssue.cordoned": () => "不接收新的副本",
  "sentence.nodeIssue.draining": () => "正在迁出副本",
  "sentence.nodeIssue.maintenance": () => "维护中",
  "sentence.nodeIssue.reservedMemory": (p: P) =>
    Number(p.nodes) > 1 ? `内存最多已预留 ${p.percent ?? ""}%` : `内存已预留 ${p.percent ?? ""}%`,
  "sentence.nodeIssue.reservedCpu": (p: P) =>
    Number(p.nodes) > 1 ? `CPU 最多已预留 ${p.percent ?? ""}%` : `CPU 已预留 ${p.percent ?? ""}%`,
  "sentence.trace.dns.ok": (p: P) => `${p.host ?? ""} 可以解析。`,
  "sentence.trace.dns.notFound": (p: P) =>
    `从集群内无法解析 ${p.host ?? ""}。集群外的 DNS 仍可能有响应，所以无法确认在集群外能否解析。`,
  "sentence.trace.dns.unknown": (p: P) => `没有查询 ${p.host ?? ""}，或查询没有及时响应。`,
  "sentence.trace.address.noStatus": (p: P) =>
    `${p.route ?? ""} 的状态中还没有地址，无法和域名的地址比对。`,
  "sentence.trace.address.unresolved": (p: P) =>
    `域名没有解析出地址，无法和 ${p.route ?? ""} 的地址比对。`,
  "sentence.trace.address.ok": (p: P) => `域名指向 ${p.route ?? ""} 提供服务的地址。`,
  "sentence.trace.address.elsewhere": (p: P) =>
    `域名指向的地址不是 ${p.route ?? ""} 的。如果集群前面有 CDN 或代理服务器，响应的会是 CDN 或代理服务器的地址。`,
  "sentence.trace.controller.classesUnreadable": (p: P) =>
    `无法读取集群的 IngressClass，所以无法判断哪个控制器负责 ${p.route ?? ""}。`,
  "sentence.trace.controller.classMissing": (p: P) =>
    `${p.route ?? ""} 指定的 IngressClass ${p.class ?? ""} 在集群中不存在。`,
  "sentence.trace.controller.unreadable": (p: P) =>
    `无法读取集群的组件，所以无法判断 ${p.route ?? ""} 的 Ingress 控制器是否在运行。`,
  "sentence.trace.controller.notRecognised": (p: P) =>
    `无法识别负责 ${p.route ?? ""} 的 Ingress 控制器${!p.controller || p.controller === "none" ? "" : ` ${p.controller ?? ""}`}，所以无法判断控制器是否在运行。`,
  "sentence.trace.controller.ok": (p: P) => `Ingress 控制器 ${p.workload ?? ""} 有就绪的副本。`,
  "sentence.trace.controller.down": (p: P) =>
    `Ingress 控制器 ${p.workload ?? ""} 没有就绪的副本，所以没有任何组件处理 ${p.route ?? ""}。`,
  "sentence.trace.certificate.defaultCertificate": (p: P) =>
    `${p.route ?? ""} 为 ${p.host ?? ""} 开启了 HTTPS，但没有指定机密变量，控制器可能会使用自己的默认证书。`,
  "sentence.trace.certificate.ok": (p: P) =>
    `${p.host ?? ""} 的证书已签发${!p.until || p.until === "none" ? `` : `，有效期至 ${p.until ?? ""}`}。`,
  "sentence.trace.certificate.notReady": (p: P) =>
    `${p.host ?? ""} 的证书 ${p.certificate ?? ""} 尚未签发${!p.reason || p.reason === "none" ? `` : `（${p.reason ?? ""}）`}。`,
  "sentence.trace.certificate.issuing": (p: P) =>
    `cert-manager 正在为 ${p.host ?? ""} 签发证书 ${p.certificate ?? ""}。`,
  "sentence.trace.certificate.pending": (p: P) =>
    `${p.host ?? ""} 的证书 ${p.certificate ?? ""} 尚未返回签发结果。`,
  "sentence.trace.certificate.unreadable": (p: P) =>
    `无法读取项目的机密变量，所以无法检查机密变量 ${p.secret ?? ""} 中 ${p.host ?? ""} 的证书。`,
  "sentence.trace.certificate.notChecked": (p: P) =>
    `机密变量 ${p.secret ?? ""} 存在，但没有检查里面是否有 ${p.host ?? ""} 的有效证书。`,
  "sentence.trace.certificate.secretMissing": (p: P) =>
    `${p.route ?? ""} 指定机密变量 ${p.secret ?? ""} 为 ${p.host ?? ""} 的证书来源，但项目中没有这个机密变量。控制器可能改用默认证书。无法确认实际使用的是哪一张。`,
  "sentence.trace.route.noStatus": (p: P) =>
    `尚未有任何组件写入 ${p.route ?? ""} 的状态，无法得知是否已生效。`,
  "sentence.trace.route.ok": (p: P) => `控制器已返回 ${p.route ?? ""} 的地址。`,
  "sentence.trace.route.accepted": (p: P) => `Gateway 已接受 ${p.route ?? ""}。`,
  "sentence.trace.route.notAccepted": (p: P) =>
    `${p.route ?? ""} 的流量入口报告 ${p.condition ?? ""} ${p.reason ?? ""}，请求无法通过。`,
  "sentence.trace.service.unreadable": (p: P) =>
    `无法读取项目的私有地址（Service），所以无法检查 ${p.endpoint ?? ""}。`,
  "sentence.trace.service.missing": (p: P) =>
    `找不到名为 ${p.endpoint ?? ""} 的私有地址（Service）。`,
  "sentence.trace.service.portMissing": (p: P) =>
    `私有地址 ${p.endpoint ?? ""} 没有端口 ${p.port ?? ""}。`,
  "sentence.trace.service.selectsOther": (p: P) =>
    `私有地址 ${p.endpoint ?? ""} 把流量转发到其他副本，而不是 ${p.service ?? ""} 的副本。`,
  "sentence.trace.service.ok": (p: P) =>
    `私有地址 ${p.endpoint ?? ""} 把流量转发到 ${p.service ?? ""}。`,
  "sentence.trace.targetPort.unknown": (p: P) =>
    `无法读取容器，所以没有检查 ${p.endpoint ?? ""} 转发到的端口。`,
  "sentence.trace.targetPort.notReached": (p: P) => `未检查：${p.endpoint ?? ""} 没有匹配的端口。`,
  "sentence.trace.targetPort.mismatch": (p: P) =>
    `${p.endpoint ?? ""} 把流量转发到端口 ${p.targetPort ?? ""}，但容器没有声明这个端口${!p.ports || p.ports === "none" ? "" : `，声明的是 ${p.ports ?? ""}`}。`,
  "sentence.trace.targetPort.undeclared": (p: P) =>
    `容器没有声明任何端口，无法得知容器是否在 ${p.endpoint ?? ""} 转发到的端口上监听。`,
  "sentence.trace.targetPort.ok": (p: P) => `${p.endpoint ?? ""} 把流量转发到容器声明的端口。`,
  "sentence.trace.ready.scaledToZero": (p: P) => `${p.service ?? ""} 的副本数设为 0。`,
  "sentence.trace.ready.ok": (p: P) =>
    `${p.service ?? ""} 有 ${p.ready ?? ""}/${p.pods ?? ""} 个副本就绪。`,
  "sentence.trace.ready.starting": (p: P) => `${p.service ?? ""} 正在启动，还没有就绪的副本。`,
  "sentence.trace.ready.noneReady": (p: P) => `${p.service ?? ""} 没有任何就绪的副本。`,
  "sentence.diagnosis.unreachable.cause.ingressClassMissing": (p: P) =>
    `发往 ${p.route ?? ""} 域名的请求无法到达 ${p.service ?? ""}：路由指定的 IngressClass ${p.class ?? ""} 在集群中不存在。`,
  "sentence.diagnosis.unreachable.why.ingressClassMissing": () =>
    "Ingress 控制器只处理自己类别的 Ingress。缺少这个类别时，就没有控制器会处理这个 Ingress。",
  "sentence.diagnosis.unreachable.fix.ingressClassMissing": (p: P) =>
    `把 ${p.route ?? ""} 的类别改成集群中已有的类别，或安装 ${p.class ?? ""} 的控制器。`,
  "sentence.diagnosis.unreachable.cause.controllerDown": (p: P) =>
    `发往 ${p.route ?? ""} 域名的请求无法到达 ${p.service ?? ""}：Ingress 控制器 ${p.workload ?? ""} 没有就绪的副本。`,
  "sentence.diagnosis.unreachable.why.controllerDown": () =>
    "Ingress 控制器负责把域名的请求带进集群。控制器没有任何就绪的副本时，这些请求就得不到响应。",
  "sentence.diagnosis.unreachable.fix.controllerDown": (p: P) =>
    `${p.workload ?? ""}${!p.namespace || p.namespace === "none" ? `` : `（${p.namespace ?? ""}）`}没有就绪的副本，从事件和日志找出原因。`,
  "sentence.diagnosis.unreachable.cause.certificateNotReady": (p: P) =>
    `${p.host ?? ""} 的 HTTPS 连接失败：证书 ${p.certificate ?? ""} 尚未签发${!p.reason || p.reason === "none" ? `` : `（${p.reason ?? ""}）`}。`,
  "sentence.diagnosis.unreachable.why.certificateNotReady": (p: P) =>
    `cert-manager 签发证书后，才会写进机密变量 ${p.secret ?? ""}。在那之前，控制器会改用默认证书，浏览器会拒绝。`,
  "sentence.diagnosis.unreachable.fix.certificateNotReady": (p: P) =>
    `查看证书 ${p.certificate ?? ""} 的状态和事件，找出还没签发的原因。`,
  "sentence.diagnosis.unreachable.cause.backendPortMissing": (p: P) =>
    `通往 ${p.service ?? ""} 的路由指定了端口 ${p.port ?? ""}，但私有地址 ${p.endpoint ?? ""} 没有这个端口。`,
  "sentence.diagnosis.unreachable.why.backendPortMissing": () =>
    "路由会按编号或名称，把流量转发到私有地址的某个端口。私有地址没有的端口收不到任何流量。",
  "sentence.diagnosis.unreachable.fix.backendPortMissing": (p: P) =>
    `让路由指向 ${p.endpoint ?? ""} 有的端口，或在 ${p.endpoint ?? ""} 加上端口 ${p.port ?? ""}。`,
  "sentence.diagnosis.unreachable.cause.selectsOther": (p: P) =>
    `通往 ${p.service ?? ""} 的路由把流量转发到 ${p.endpoint ?? ""}，但 ${p.endpoint ?? ""} 会转发到其他副本，而不是 ${p.service ?? ""} 的副本。`,
  "sentence.diagnosis.unreachable.why.selectsOther": () =>
    "私有地址只会把流量转发到标签符合 selector 的副本。",
  "sentence.diagnosis.unreachable.fix.selectsOther": (p: P) =>
    `让 ${p.endpoint ?? ""} 的 selector 匹配 ${p.service ?? ""} 的标签，或让路由改为指向 ${p.service ?? ""} 自己的私有地址。`,
  "sentence.gap.databaseWithoutOperator.s3": (p: P) =>
    `${p.service ?? ""} 直接运行 ${p.software ?? ""}，没有 operator 管理，磁盘也没有定时备份。${p.operator ?? ""} 管理的数据库可以备份到 S3、运行多个副本，并在故障时自动切换。新数据库是空的，请先导出数据再导入。${p.tool ? `${p.service ?? ""} 由 ${p.tool} 管理，请在 ${p.tool} 的配置里修改。` : ""}`,
  "sentence.gap.databaseWithoutOperator.dragonfly": (p: P) =>
    `${p.service ?? ""} 直接运行 ${p.software ?? ""}，没有 operator 管理，磁盘也没有定时备份。${p.operator ?? ""} 运行的是 Dragonfly，可以把快照存到磁盘、运行多个副本，并在故障时自动切换。Redis 客户端可以直接连接。新数据库是空的，请把需要的数据复制过去。${p.tool ? `${p.service ?? ""} 由 ${p.tool} 管理，请在 ${p.tool} 的配置里修改。` : ""}`,
  "sentence.gap.ephemeralData.none": (p: P) =>
    `${p.container ?? ""} 把 ${p.software ?? ""} 数据存在 ${p.path ?? ""}，但这个路径不在磁盘上，每次替换副本都会丢失数据。`,
  "sentence.gap.ephemeralData.statefulSet": (p: P) =>
    `${p.container ?? ""} 把 ${p.software ?? ""} 数据存在 ${p.path ?? ""}，但这个路径没有会保留数据的磁盘，每次替换副本都会丢失数据。这个服务创建后就不能再添加磁盘。请先导出数据、删除服务，再重新创建，并把磁盘挂载到 ${p.path ?? ""}。`,
  "sentence.gap.ephemeralData.ephemeral": (p: P) =>
    `${p.container ?? ""} 把 ${p.software ?? ""} 数据存在 ${p.path ?? ""} 的临时磁盘上。替换副本时，磁盘和里面的数据会一起删除。`,
}
