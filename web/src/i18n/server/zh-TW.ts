import { durationOf, items, joinWords, type P } from "@/i18n/sentence-parts"

const seconds = (n: number) => `${n} 秒`
const minutes = (n: number) => `${n} 分鐘`
const words = (list: string[]) => joinWords(list, "、", "、")
const duration = (value: string | undefined) => durationOf(value, seconds, minutes)

const runTail = (p: P) =>
  `${p.output ? `結束時印出：「${p.output}」。` : ""}${p.ownerMessage ? `負責執行的 ${p.ownerKind ?? "控制器"} 記錄：「${p.ownerMessage}」。` : ""}`

export const serverZhTw = {
  "sentence.diagnosis.crashLoop.why.backOff": (p: P) =>
    `容器已重新啟動 ${p.restarts ?? ""} 次。叢集每次都會重新啟動容器，重試間隔會越來越長，預設最長 5 分鐘。`,
  "sentence.diagnosis.crashLoop.why.exitsZero": (p: P) =>
    `服務應該持續運作，所以程式一結束，即使是正常結束，叢集也會重新啟動（目前 ${p.restarts ?? ""} 次）。`,
  "sentence.diagnosis.runFailed.why.exitCode": (p: P) =>
    `程式的結束碼不是 0，就算執行失敗。這次的結束碼是 ${p.exitCode ?? ""}。${runTail(p)}`,
  "sentence.diagnosis.runFailed.why.gaveUp": (p: P) =>
    `${!p.backoffLimit || p.backoffLimit === "none" ? `這項工作重試後已放棄，最後一次的結束碼是 ${p.exitCode ?? ""}。` : `${p.backoffLimit === "0" ? `這項工作失敗後不會重試，這次的結束碼是 ${p.exitCode ?? ""}。` : `這項工作已放棄：執行失敗時會重試 ${p.backoffLimit ?? ""} 次，最後一次的結束碼也是 ${p.exitCode ?? ""}。`}`}${runTail(p)}`,
  "sentence.diagnosis.outOfMemory.why.limit": (p: P) =>
    `每個副本最多只能使用 ${p.limit ?? ""} 記憶體，達到上限時系統會直接終止程式，程式來不及處理。`,
  "sentence.diagnosis.outOfMemory.why.noLimit": () =>
    "沒有記憶體上限時，程式可持續使用記憶體。伺服器記憶體不足時，系統會終止使用記憶體最多的程式。",
  "sentence.diagnosis.imagePull.why": () =>
    "叢集要先下載映像檔才能啟動容器。下載失敗時會反覆重試，重試間隔越來越長。",
  "sentence.diagnosis.probeFailure.why.liveness": (p: P) =>
    `${!p.period || p.period === "none" ? "存活檢查連續失敗幾次後，叢集就會重新啟動容器。" : `${p.periodDefault === "true" ? `${p.thresholdDefault === "true" ? `預設情況下，叢集每 ${duration(p.period)}檢查一次。連續失敗 ${p.threshold ?? ""} 次，也就是約 ${duration(p.total)}後，叢集就會重新啟動容器。` : `叢集每 ${duration(p.period)}檢查一次。連續失敗 ${p.threshold ?? ""} 次，也就是約 ${duration(p.total)}後，叢集就會重新啟動容器。預設檢查間隔是 ${duration(p.period)}。`}` : `叢集每 ${duration(p.period)}檢查一次。連續失敗 ${p.threshold ?? ""} 次，也就是約 ${duration(p.total)}後，叢集就會重新啟動容器。${p.thresholdDefault === "true" ? `失敗次數門檻預設為 ${p.threshold ?? ""} 次。` : ""}`}`}`,
  "sentence.diagnosis.probeFailure.why.readiness": (p: P) =>
    `${!p.period || p.period === "none" ? "就緒檢查失敗期間，容器不會從私有位址收到流量。" : `${p.periodDefault === "true" ? `${p.thresholdDefault === "true" ? `預設情況下，叢集每 ${duration(p.period)}檢查一次。連續失敗 ${p.threshold ?? ""} 次，也就是約 ${duration(p.total)}後，容器就不會從私有位址收到流量，直到檢查再次通過。` : `叢集每 ${duration(p.period)}檢查一次。連續失敗 ${p.threshold ?? ""} 次，也就是約 ${duration(p.total)}後，容器就不會從私有位址收到流量，直到檢查再次通過。預設檢查間隔是 ${duration(p.period)}。`}` : `叢集每 ${duration(p.period)}檢查一次。連續失敗 ${p.threshold ?? ""} 次，也就是約 ${duration(p.total)}後，容器就不會從私有位址收到流量，直到檢查再次通過。${p.thresholdDefault === "true" ? `失敗次數門檻預設為 ${p.threshold ?? ""} 次。` : ""}`}`}`,
  "sentence.diagnosis.probeFailure.why.startup": (p: P) => {
    if (!p.period || p.period === "none")
      return "其他檢查會等啟動檢查通過。沒有在時限內通過時，叢集會重新啟動容器。"
    const main = `容器有 ${p.threshold ?? ""} \xD7 ${duration(p.period)}（${duration(p.total)}）可以通過啟動檢查，超過時叢集會重新啟動容器。`
    if (p.periodDefault === "true" && p.thresholdDefault === "true") return `預設情況下，${main}`
    if (p.periodDefault === "true") return `${main}預設是每 ${duration(p.period)}檢查一次。`
    return `${main}${p.thresholdDefault === "true" ? `預設是 ${p.threshold ?? ""} 次。` : ""}`
  },
  "sentence.diagnosis.configMissing.cause.object": (p: P) =>
    `${p.container ?? ""} 無法啟動：${p.object === "Secret" ? `機密變數 ${p.name ?? ""}` : `設定檔 ${p.name ?? ""}`} 不存在。`,
  "sentence.diagnosis.configMissing.cause.key": (p: P) =>
    `${p.container ?? ""} 無法啟動：${p.object === "Secret" ? `機密變數 ${p.name ?? ""}` : `設定檔 ${p.name ?? ""}`} 中沒有 ${p.key ?? ""}。`,
  "sentence.diagnosis.configMissing.cause.unknown": (p: P) =>
    `${p.container ?? ""} 無法啟動：缺少要讀取的機密變數或設定檔。`,
  "sentence.diagnosis.configMissing.cause.volume": (p: P) =>
    `${!p.container || p.container === "none" ? `副本 ${p.pod ?? ""}` : `${p.container ?? ""}`} 無法啟動：掛載 ${p.volume ?? ""} 取自 ${p.object === "Secret" ? `機密變數 ${p.name ?? ""}` : `設定檔 ${p.name ?? ""}`}，但專案中找不到。`,
  "sentence.diagnosis.configMissing.why": () =>
    "容器要讀取的機密變數和設定檔，以及容器指定的鍵，都存在後，叢集才會啟動容器。",
  "sentence.diagnosis.configMissing.why.volume": () =>
    "叢集會先完成所有掛載，再啟動副本的容器。機密變數或設定檔如果不存在，就無法掛載，容器會一直等待。",
  "sentence.diagnosis.configMissing.fix.object": (p: P) =>
    `在專案中新增 ${p.object === "Secret" ? `機密變數 ${p.name ?? ""}` : `設定檔 ${p.name ?? ""}`}，或讓容器不再讀取。`,
  "sentence.diagnosis.configMissing.fix.key": (p: P) =>
    `在 ${p.object === "Secret" ? `機密變數 ${p.name ?? ""}` : `設定檔 ${p.name ?? ""}`} 加上 ${p.key ?? ""}，或讓容器不再讀取。`,
  "sentence.diagnosis.configMissing.fix.unknown": () =>
    "副本的事件會說明缺少什麼。補上缺少的項目，或讓容器不再讀取。",
  "sentence.diagnosis.configMissing.fix.volume": (p: P) =>
    `在專案中新增 ${p.object === "Secret" ? `機密變數 ${p.name ?? ""}` : `設定檔 ${p.name ?? ""}`}，或移除掛載 ${p.volume ?? ""}。`,
  "sentence.diagnosis.unschedulable.cause.cpu": (p: P) =>
    `${p.service ?? ""} 正在等待可用資源：所有伺服器的可用 CPU 都不足。`,
  "sentence.diagnosis.unschedulable.cause.memory": (p: P) =>
    `${p.service ?? ""} 正在等待可用資源：所有伺服器的可用記憶體都不足。`,
  "sentence.diagnosis.unschedulable.cause.placement": (p: P) =>
    `${p.service ?? ""} 正在等待允許這項服務執行的伺服器。`,
  "sentence.diagnosis.unschedulable.cause.other": (p: P) =>
    `${p.service ?? ""} 正在等待可以執行的伺服器。`,
  "sentence.diagnosis.unschedulable.why": (p: P) =>
    `伺服器的可用資源必須達到副本的保留量，才能執行副本。叢集的說明：${p.message ?? ""}`,
  "sentence.diagnosis.unschedulable.cause.claimMissing": (p: P) =>
    `${p.service ?? ""} 無法啟動，因為找不到要掛載的磁碟 ${p.claim ?? ""}。`,
  "sentence.diagnosis.unschedulable.cause.claimUnbound": (p: P) =>
    `${p.service ?? ""} 無法啟動，因為磁碟還沒就緒。`,
  "sentence.diagnosis.unschedulable.whyClaim": (p: P) =>
    `磁碟就緒後，副本才能啟動。叢集的說明：${p.message ?? ""}`,
  "sentence.diagnosis.unschedulable.fix.claimMissing": (p: P) =>
    `建立名為 ${p.claim ?? ""} 的磁碟，或讓服務改用現有的磁碟。`,
  "sentence.diagnosis.unschedulable.fix.claimUnbound": () =>
    "磁碟的事件會說明為什麼還沒分配到儲存空間。常見原因是叢集沒有預設的儲存類別。",
  "sentence.diagnosis.unschedulable.fix.cpu": () => "減少保留的 CPU、減少副本數，或新增伺服器。",
  "sentence.diagnosis.unschedulable.fix.memory": () =>
    "減少保留的記憶體、減少副本數，或新增伺服器。",
  "sentence.diagnosis.unschedulable.fix.placement": () =>
    "檢查服務能在哪些伺服器上執行（node selector、affinity、tolerations）。",
  "sentence.diagnosis.unschedulable.fix.other": () => "副本事件中有排程器的完整回應。",
  "sentence.diagnosis.quotaBlocked.cause": (p: P) =>
    `${p.service ?? ""} 無法再啟動更多副本：已達到專案用量上限 ${p.quota ?? ""}。`,
  "sentence.diagnosis.quotaBlocked.why": (p: P) =>
    `專案用量上限 ${p.quota ?? ""} 限制所有服務加起來能保留的量，超過時叢集會拒絕新的副本。`,
  "sentence.diagnosis.quotaBlocked.fix": () =>
    "減少副本數、調低每個副本的保留量，或請聯絡叢集管理員調高上限。",
  "sentence.diagnosis.podSecurity.cause.runsAsRoot": (p: P) =>
    `${p.container ?? ""} 無法啟動：映像檔以 root 執行，但服務的安全性設為「嚴格」。`,
  "sentence.diagnosis.podSecurity.cause.nonNumericUser": (p: P) =>
    `${p.container ?? ""} 無法啟動。服務的安全性設為「嚴格」，但映像檔用名稱指定使用者，叢集無法確認使用者不是 root。`,
  "sentence.diagnosis.podSecurity.cause.refused": (p: P) =>
    `${p.service ?? ""} 無法啟動副本：不符合專案的 Pod Security 等級 ${p.level ?? ""}。`,
  "sentence.diagnosis.podSecurity.why.runAsNonRoot": () =>
    "「嚴格」安全性要求叢集不以 root 啟動容器。叢集會檢查映像檔執行的使用者，遇到 root 或無法檢查的使用者就拒絕啟動。",
  "sentence.diagnosis.podSecurity.why.refused": (p: P) =>
    `叢集會拒絕不符合專案 ${p.level ?? ""} 等級的副本：${p.breaks ?? ""}。`,
  "sentence.diagnosis.podSecurity.fix.compatible": () =>
    "在服務設定中把安全性改為「相容」。若要維持「嚴格」，可改用不需要 root 的映像檔，例如用 nginxinc/nginx-unprivileged 取代 nginx，或在 Dockerfile 中用數字指定使用者，例如 USER 1000。",
  "sentence.diagnosis.podSecurity.fix.numericUser": () =>
    "在映像檔中用數字指定使用者，例如用 USER 101 取代 USER nginx。也可以在服務設定中把安全性設為「相容」。",
  "sentence.diagnosis.podSecurity.fix.strict": () =>
    "專案只允許安全性設為「嚴格」的服務。在服務設定中把安全性設為「嚴格」，或請聯絡叢集管理員把專案的 Pod Security 等級設為 baseline。",
  "sentence.diagnosis.podSecurity.fix.privileged": (p: P) =>
    `服務有些設定不符合專案的 ${p.level ?? ""} 等級。移除這些設定，或請聯絡叢集管理員放寬限制。`,
  "sentence.diagnosis.unreachable.cause.noService": (p: P) =>
    `叢集中的其他服務無法透過私有位址連線到 ${p.service ?? ""}，因為還沒有私有位址（Service）。`,
  "sentence.diagnosis.unreachable.cause.targetPort": (p: P) =>
    `${p.endpoint ?? ""} 把流量轉送到連接埠 ${p.targetPort ?? ""}，但 ${p.service ?? ""} 的容器沒有宣告這個連接埠${!p.ports || p.ports === "none" ? "" : `，宣告的是 ${p.ports ?? ""}`}。`,
  "sentence.diagnosis.routeNotAccepted.cause": (p: P) =>
    `送到 ${p.route ?? ""} 網域的請求無法到達 ${p.service ?? ""}：流量入口回報 ${p.condition ?? ""} ${p.reason ?? ""}。`,
  "sentence.diagnosis.unreachable.why.noService": (p: P) =>
    `${!p.from || p.from === "none" ? `路由以名稱 ${!p.endpoint || p.endpoint === "none" ? `${p.service ?? ""}` : `${p.endpoint ?? ""}`} 轉送流量，但只有同名的私有位址（Service）才能接收。` : `${p.from ?? ""} 以名稱 ${p.service ?? ""} 轉送流量，但只有同名的私有位址（Service）才能接收。`}`,
  "sentence.diagnosis.unreachable.why.targetPort": () =>
    "私有位址會轉送到自己指定的連接埠。用名稱指定時，必須是容器宣告的連接埠。",
  "sentence.diagnosis.routeNotAccepted.why": () =>
    "網域的流量入口必須接受這條路由，並找到路由指定的位址，請求才會通過。",
  "sentence.diagnosis.unreachable.fix.noService": () =>
    "新增私有位址（Service），讓其他服務或網域可以把流量轉送到這個服務。",
  "sentence.diagnosis.unreachable.fix.targetPort": () => "讓私有位址指向容器宣告的連接埠。",
  "sentence.diagnosis.routeNotAccepted.fix": () =>
    "檢查路由使用的流量入口，以及路由指向的位址；路由的狀態會指出是哪一個有問題。",
  "sentence.diagnosis.unexplained.cause.waiting": (p: P) =>
    `${p.stuck === "true" ? `${p.service ?? ""} 的部署卡住了：新副本 ${p.pod ?? ""} 正在等待（${p.reason ?? ""}）。` : `${p.pod ?? ""} 未在執行：${p.container ?? ""} 正在等待（${p.reason ?? ""}）。`}`,
  "sentence.diagnosis.unexplained.cause.terminated": (p: P) =>
    `${p.stuck === "true" ? `${p.service ?? ""} 的部署卡住了：新副本 ${p.pod ?? ""} 已停止（${p.reason ?? ""}）。` : `${p.pod ?? ""} 未在執行：${p.container ?? ""} 已停止（${p.reason ?? ""}）。`}`,
  "sentence.diagnosis.unexplained.cause.pending": (p: P) =>
    `${p.stuck === "true" ? `${p.service ?? ""} 的部署卡住了：新副本 ${p.pod ?? ""} 尚未啟動（Pending）。` : `${p.pod ?? ""} 尚未啟動（Pending）。`}`,
  "sentence.diagnosis.unexplained.cause.notReady": (p: P) =>
    `${p.stuck === "true" ? `${p.service ?? ""} 的部署卡住了：新副本 ${p.pod ?? ""} ${!p.check || p.check === "none" ? `正在執行，但尚未就緒` : `正在執行，但沒有通過就緒檢查（${p.check ?? ""}）`}。` : `${p.pod ?? ""} ${!p.check || p.check === "none" ? `正在執行，但尚未就緒` : `正在執行，但沒有通過就緒檢查（${p.check ?? ""}）`}。`}`,
  "sentence.diagnosis.unexplained.cause.phase": (p: P) =>
    `${p.stuck === "true" ? `${p.service ?? ""} 的部署卡住了：新副本 ${p.pod ?? ""} 的狀態是 ${p.phase ?? ""}。` : `${p.pod ?? ""} 的狀態是 ${p.phase ?? ""}。`}`,
  "sentence.diagnosis.unexplained.cause.none": (p: P) =>
    `${p.stuck === "true" ? `${p.service ?? ""} 的部署卡住了。` : `${!p.reason || p.reason === "none" ? `${p.service ?? ""} 異常。` : `${p.service ?? ""} 異常（${p.reason ?? ""}）。`}`}`,
  "sentence.diagnosis.unexplained.why.event": (p: P) =>
    `最新的事件：${p.event ?? ""}，「${p.note ?? ""}」。${!p.serving || p.serving === "none" ? `` : p.serving === "0" ? `` : `上一個版本的 ${p.serving ?? ""} 個副本仍在提供服務。`}`,
  "sentence.diagnosis.unexplained.why.noEvent": (p: P) =>
    `叢集沒有相關的事件。${!p.serving || p.serving === "none" ? `` : p.serving === "0" ? `` : `上一個版本的 ${p.serving ?? ""} 個副本仍在提供服務。`}`,
  "sentence.diagnosis.unexplained.why.jobFailed": (p: P) =>
    `這項工作已失敗：${p.reason ?? ""}${p.message ? `，「${p.message}」` : ""}。${p.ownerMessage ? `負責執行的 ${p.ownerKind ?? "控制器"} 記錄：「${p.ownerMessage}」。` : ""}${p.event ? `最新的事件：${p.event}，「${p.note ?? ""}」。` : ""}`,
  "sentence.diagnosis.unexplained.fix.multiAttach": (p: P) =>
    `確認哪個副本和哪台伺服器還在使用 ${p.service ?? ""} 的磁碟。等磁碟安全卸離後再試一次。`,
  "sentence.diagnosis.unexplained.fix.outOfMemory": () =>
    "調高記憶體上限。「用量」會顯示用量與上限的差距。上限不會預先保留記憶體，所以伺服器的可用記憶體至少要達到上限。",
  "sentence.diagnosis.unexplained.fix.evictedDisk": () =>
    "伺服器的磁碟空間不足，停止了這個副本。新副本會自動啟動。舊副本寫在磁碟以外的資料不會保留。把資料存到磁碟並控制日誌大小，或請聯絡叢集管理員清出伺服器的磁碟空間。",
  "sentence.diagnosis.unexplained.fix.evictedMemory": () =>
    "伺服器的記憶體不足，先停止了這個副本。把記憶體保留量設得接近實際用量，這個副本就會排到最後才停止。即使副本閒置，保留的記憶體也不會讓給其他副本。",
  "sentence.diagnosis.unexplained.fix.evicted": () =>
    "伺服器資源不足，停止了這個副本。新副本會自動啟動。停止的副本會在事件中顯示哪種資源不足。",
  "sentence.diagnosis.unexplained.fix.waiting": (p: P) =>
    `檢視副本 ${p.pod ?? ""} 的事件，確認伺服器在等什麼。`,
  "sentence.diagnosis.unexplained.fix.terminated": (p: P) =>
    `從 ${p.pod ?? ""} 的日誌和事件找出停止原因。`,
  "sentence.diagnosis.unexplained.fix.pending": (p: P) =>
    `檢視副本 ${p.pod ?? ""} 的事件，確認為什麼還沒排程或啟動。`,
  "sentence.diagnosis.unexplained.fix.notReady": (p: P) =>
    `確認應用程式在就緒檢查探測的位置有回應，並檢視 ${p.pod ?? ""} 的日誌。`,
  "sentence.diagnosis.unexplained.fix.phase": (p: P) => `開啟 ${p.pod ?? ""} 的事件和日誌。`,
  "sentence.diagnosis.unexplained.fix.none": (p: P) => `開啟 ${p.service ?? ""} 的事件。`,
  "sentence.diagnosis.unexplained.fix.jobFailed": () => "依上方訊息排除問題，再重新執行工作。",
  "sentence.diagnosis.unexplained.cause.replicaFailure": (p: P) =>
    `叢集無法建立 ${p.service ?? ""} 的副本。`,
  "sentence.diagnosis.unexplained.why.replicaFailure": (p: P) =>
    `叢集回報：「${p.message ?? ""}」。`,
  "sentence.diagnosis.unexplained.fix.replicaFailure": () =>
    "依訊息排除問題。叢集會自動重試，不需要重新啟動服務。",
  "sentence.diagnosis.wrongPort.cause": (p: P) =>
    `${p.container ?? ""} 沒有監聽連接埠 ${p.port ?? ""}。`,
  "sentence.diagnosis.wrongPort.why": (p: P) =>
    `Zeabur 開源版把 PORT 設成 ${p.port ?? ""}，也會檢查這個連接埠。連線一直被拒絕，已經超過一分鐘。`,
  "sentence.diagnosis.wrongPort.fix.none": () =>
    "讓應用程式讀取 PORT，或改用實際監聽的連接埠。日誌通常會顯示監聽的連接埠。如果只監聽 127.0.0.1，改成監聽 0.0.0.0。",
  "sentence.diagnosis.wrongPort.fix.declared": (p: P) =>
    `映像檔宣告的連接埠是 ${p.to ?? ""}。改用這個連接埠，或讓應用程式讀取 PORT。如果只監聽 127.0.0.1，改成監聽 0.0.0.0。`,
  "sentence.diagnosis.buildFailed.cause": (p: P) =>
    p.serving === "true"
      ? `${p.service ?? ""} 最新的建置失敗，上一個版本仍在執行。`
      : `${p.service ?? ""} 建置失敗。`,
  "sentence.diagnosis.buildFailed.why.deployKey": () => "Git 主機不接受部署金鑰。",
  "sentence.diagnosis.buildFailed.why.token": () => "Git 主機不接受存取權杖。",
  "sentence.diagnosis.buildFailed.why.outOfMemory": () => "建置時記憶體不足。",
  "sentence.diagnosis.buildFailed.why.message": (p: P) => `建置工具回報：「${p.message ?? ""}」。`,
  "sentence.diagnosis.buildFailed.why.none": () => "建置工具沒有說明原因。",
  "sentence.diagnosis.buildFailed.fix.deployKey": () =>
    "把金鑰加入儲存庫的部署金鑰，不要授予寫入權限。",
  "sentence.diagnosis.buildFailed.fix.token": () => "確認權杖仍能讀取儲存庫。",
  "sentence.diagnosis.buildFailed.fix.outOfMemory": () =>
    "調高這個專案的建置記憶體，或縮小建置的內容。",
  "sentence.diagnosis.buildFailed.fix.steps": () => "開啟建置，檢視失敗的步驟。",
  "sentence.diagnosis.domain.cause.missing": (p: P) => `${p.address ?? ""} 沒有 DNS 紀錄。`,
  "sentence.diagnosis.domain.cause.elsewhere": (p: P) =>
    `${p.address ?? ""} 指向 ${p.resolved ?? ""}，沒有指向這個叢集。`,
  "sentence.diagnosis.domain.cause.readAsAddress": (p: P) =>
    `${p.address ?? ""} 指向 ${p.resolved ?? ""}，沒有指向這個叢集。`,
  "sentence.diagnosis.domain.why.missing": () => "瀏覽器要先從 DNS 查到伺服器的位址，才能連線。",
  "sentence.diagnosis.domain.why.elsewhere": () => "如果前面有 CDN 或代理，這是正常的。",
  "sentence.diagnosis.domain.why.readAsAddress": () =>
    "sslip.io 把位址前面的數字也讀成位址的一部分。",
  "sentence.diagnosis.domain.fix.missing": (p: P) =>
    p.records
      ? `到 DNS 服務商新增這筆紀錄：${p.records}`
      : "請聯絡叢集管理員確認叢集的入口位址，再到 DNS 服務商新增紀錄。",
  "sentence.diagnosis.domain.fix.elsewhere": (p: P) =>
    p.records
      ? `如果沒有使用 CDN 或代理，把紀錄改成：${p.records}`
      : "如果沒有使用 CDN 或代理，把紀錄改成叢集的入口位址。",
  "sentence.diagnosis.domain.fix.readAsAddress": () =>
    "讓名稱以英文字母結尾，或把位址中的點換成 -，例如 203-0-113-7。",
  "sentence.diagnosis.crashLoop.cause.exitCode": (p: P) =>
    `${p.container ?? ""} 反覆崩潰、重新啟動。`,
  "sentence.diagnosis.crashLoop.cause.exitsZero": (p: P) =>
    `${p.container ?? ""} 反覆正常結束後又重新啟動。`,
  "sentence.diagnosis.crashLoop.cause.notExecutable": (p: P) =>
    `${p.container ?? ""} 無法執行指令：檔案不可執行。`,
  "sentence.diagnosis.crashLoop.cause.commandNotFound": (p: P) =>
    `${p.container ?? ""} 無法執行指令：映像檔中沒有這個指令。`,
  "sentence.diagnosis.crashLoop.cause.killed": (p: P) =>
    `${p.container ?? ""} 反覆被強制終止、重新啟動。`,
  "sentence.diagnosis.crashLoop.cause.terminated": (p: P) =>
    `${p.container ?? ""} 反覆收到停止要求後重新啟動。`,
  "sentence.diagnosis.crashLoop.fix.exitsZero": () =>
    "服務必須持續運作。只需要執行一次的程式，改用批次工作（Job）。",
  "sentence.diagnosis.crashLoop.fix.command": () => "檢查映像檔的 entrypoint、command 與 args。",
  "sentence.diagnosis.crashLoop.fix.killed": () => "容器是被強制終止的：檢查記憶體用量與存活檢查。",
  "sentence.diagnosis.crashLoop.fix.terminated": () => "檢查存活檢查，以及是什麼讓程式停止。",
  "sentence.diagnosis.crashLoop.fix.logs": () => "錯誤訊息在重新啟動前那次執行的日誌中。",
  "sentence.diagnosis.runFailed.fix.logs": () => "錯誤訊息在失敗那次執行的日誌中。",
  "sentence.diagnosis.runFailed.cause.exitCode": (p: P) => `${p.container ?? ""} 上一次執行失敗。`,
  "sentence.diagnosis.runFailed.cause.exitsZero": (p: P) =>
    `${p.container ?? ""} 上一次執行意外結束。`,
  "sentence.diagnosis.runFailed.cause.notExecutable": (p: P) =>
    `${p.container ?? ""} 上一次執行無法啟動指令：檔案不可執行。`,
  "sentence.diagnosis.runFailed.cause.commandNotFound": (p: P) =>
    `${p.container ?? ""} 上一次執行在映像檔中找不到指令。`,
  "sentence.diagnosis.runFailed.cause.killed": (p: P) =>
    `${p.container ?? ""} 上一次執行被強制終止。`,
  "sentence.diagnosis.runFailed.cause.terminated": (p: P) =>
    `${p.container ?? ""} 上一次執行收到停止要求而結束。`,
  "sentence.diagnosis.outOfMemory.cause.limit": (p: P) =>
    `${p.container ?? ""} 記憶體用盡，已被系統終止。`,
  "sentence.diagnosis.outOfMemory.cause.noLimit": (p: P) =>
    `伺服器的記憶體不足，系統終止了 ${p.container ?? ""}。`,
  "sentence.diagnosis.outOfMemory.fix.limit": (p: P) =>
    `把記憶體上限調高${p.limit ? `到超過 ${p.limit}` : ""}。「用量」會顯示用量與上限的差距。上限不會預先保留記憶體，所以伺服器的可用記憶體至少要達到上限。`,
  "sentence.diagnosis.outOfMemory.fix.noLimit": () => "依實際用量設定記憶體的保留量與上限。",
  "sentence.diagnosis.imagePull.cause.notFound": (p: P) =>
    `${p.container ?? ""} 無法下載映像檔 ${p.image ?? ""}：映像檔倉庫沒有這個映像檔。`,
  "sentence.diagnosis.imagePull.cause.unauthorized": (p: P) =>
    `${p.container ?? ""} 無法下載映像檔：映像檔倉庫拒絕了登入資訊。`,
  "sentence.diagnosis.imagePull.cause.rateLimited": (p: P) =>
    `${p.container ?? ""} 無法下載映像檔，因為映像檔倉庫限制了請求頻率。`,
  "sentence.diagnosis.imagePull.cause.unreachable": (p: P) =>
    `${p.container ?? ""} 無法下載映像檔：無法連線到映像檔倉庫。`,
  "sentence.diagnosis.imagePull.cause.invalidName": (p: P) =>
    `${p.container ?? ""} 的映像檔名稱 ${p.image ?? ""} 有誤。`,
  "sentence.diagnosis.imagePull.cause.unknown": (p: P) =>
    `${p.container ?? ""} 無法下載映像檔 ${p.image ?? ""}。`,
  "sentence.diagnosis.imagePull.fix.notFound": () => "確認映像檔的名稱與版本標籤。",
  "sentence.diagnosis.imagePull.fix.unauthorized": () =>
    "在服務的映像檔設定中，新增或修改映像檔倉庫的登入資訊。",
  "sentence.diagnosis.imagePull.fix.rateLimited": () => "登入映像檔倉庫，或改用鏡像站。",
  "sentence.diagnosis.imagePull.fix.unreachable": () => "檢查伺服器的網路與 DNS。",
  "sentence.diagnosis.imagePull.fix.invalidName": () => "修正映像檔名稱。",
  "sentence.diagnosis.imagePull.fix.unknown": () => "副本事件中有映像檔倉庫的回應。",
  "sentence.diagnosis.probeFailure.cause.liveness": (p: P) =>
    `${p.container ?? ""} 的存活檢查失敗 ${p.count ?? ""} 次${!p.output || p.output === "none" ? `。` : `：${p.output ?? ""}`}`,
  "sentence.diagnosis.probeFailure.cause.readiness": (p: P) =>
    `${p.container ?? ""} 的就緒檢查失敗 ${p.count ?? ""} 次${!p.output || p.output === "none" ? `。` : `：${p.output ?? ""}`}`,
  "sentence.diagnosis.probeFailure.cause.startup": (p: P) =>
    `${p.container ?? ""} 沒有在時限內完成啟動。`,
  "sentence.diagnosis.probeFailure.fix.liveness": () =>
    "到健康檢查確認存活檢查的路徑、連接埠與時間設定。",
  "sentence.diagnosis.probeFailure.fix.readiness": () =>
    "到健康檢查確認就緒檢查的路徑、連接埠與時間設定。",
  "sentence.diagnosis.probeFailure.fix.startup": () =>
    "如果只是啟動較慢，到健康檢查放寬時限；如果早該完成啟動，日誌會說明原因。",
  "sentence.gap.denominator": (p: P) =>
    `HPA ${p.name ?? ""} 計算 ${p.target ?? ""} 使用率時需要資源請求量。檢查執行中 Pod 的 ${p.missing ?? ""}。`,
  "sentence.gap.metric": (p: P) =>
    `HPA ${p.name ?? ""} 無法讀取擴縮指標（${p.reason ?? ""}）。檢查指標來源和 HPA 事件。`,
  "sentence.gap.capped": (p: P) =>
    `HPA ${p.name ?? ""} 需要的副本數超過上限 ${p.max ?? ""}。調高上限前請先確認叢集容量。`,
  "sentence.gap.conflict": (p: P) =>
    `多個 HPA 都以 ${p.name ?? ""} 為目標（${p.autoscalers ?? ""}）。選一個負責調整副本數。`,
  "sentence.gap.budget": (p: P) =>
    `${p.count ?? ""} 個副本正常，但中斷預算 ${p.name ?? ""} 不允許驅逐任何副本。清空伺服器（drain）前，先確認可用性需求。`,
  "sentence.gap.overlap": (p: P) =>
    `副本 ${p.name ?? ""} 同時符合多個中斷預算（PodDisruptionBudget）：${p.budgets ?? ""}。維護前先檢查各自的選取條件。`,
  "sentence.gap.unmatched": (p: P) =>
    `Service ${p.name ?? ""} 選不到任何 Pod 或工作負載範本。核對標籤是否符合 ${p.selector ?? ""}。`,
  "sentence.gap.backendMissing": (p: P) =>
    `Ingress ${p.name ?? ""} 指向不存在的 Service ${p.backend ?? ""}。核對這個 Namespace 的後端名稱。`,
  "sentence.gap.backendPort": (p: P) =>
    `Ingress ${p.name ?? ""} 指定的 ${p.port ?? ""} 不在 Service ${p.backend ?? ""} 的連接埠列表裡。核對名稱或編號。`,
  "sentence.gap.governing": (p: P) =>
    `StatefulSet ${p.name ?? ""} 指定的 Service ${p.backend ?? ""} 不存在。檢查 serviceName 和副本的 DNS 紀錄。`,
  "sentence.gap.envConfig": (p: P) =>
    `${p.name ?? ""} 把 ConfigMap 的值設為環境變數（${p.refs ?? ""}）。修改這些值後，重新啟動受影響的容器。`,
  "sentence.gap.mountConfig": (p: P) =>
    `${p.name ?? ""} 用 subPath 掛載來自 ConfigMap 的檔案（${p.refs ?? ""}）。重建 Pod 以更新掛載的檔案。`,
  "sentence.gap.rolloutVolume": (p: P) =>
    `${p.name ?? ""} 滾動更新時，兩個 Pod 可能同時需要 ${p.claim ?? ""}（${p.mode ?? ""}）。檢查排程位置。ReadWriteOnce 只允許在同一台伺服器上共用。ReadWriteOncePod 只允許一個 Pod 使用。`,
  "sentence.gap.binding": (p: P) =>
    `${p.name ?? ""} 用 nodeName 直接指定伺服器 ${p.node ?? ""}，略過了未繫結的磁碟宣告 ${p.claim ?? ""} 所需的排程步驟。改用 nodeSelector，讓排程器能觸發繫結。`,
  "sentence.gap.schedule": (p: P) =>
    `CronJob ${p.name ?? ""} 只允許延遲 ${p.seconds ?? ""} 秒啟動，控制器可能錯過。建議將期限調到至少 10 秒。`,
  "sentence.gap.paused": (p: P) =>
    `Deployment ${p.name ?? ""} 已暫停，更新的副本數尚未達到 ${p.desired ?? ""}。準備好後請恢復部署。`,
  "sentence.gap.probePort": (p: P) =>
    `${p.name ?? ""} 的健康檢查用了所屬容器未宣告的連接埠名稱（${p.ports ?? ""}）。核對各容器 ports 欄位中的名稱。`,
  "sentence.gap.lost": (p: P) =>
    `磁碟宣告（PVC）${p.name ?? ""} 已失去原本繫結的磁碟。更換宣告前，先確認磁碟和備份的狀態。`,
  "sentence.gap.dnsEgress": (p: P) =>
    `輸出流量政策擋住了 ${p.name ?? ""} 連往叢集標準 DNS 伺服器的流量。確認實際使用的 DNS 伺服器及其 UDP 與 TCP 連接埠。`,
  "sentence.gap.resourceLimits.none": (p: P) =>
    `${p.container ?? ""} 沒有設定 CPU 或記憶體的保留量或用量上限。`,
  "sentence.gap.resourceLimits.partial": (p: P) =>
    `${p.container ?? ""} 沒有設定 ${words(items(p.missing))}。`,
  "sentence.gap.healthChecks.none": (p: P) =>
    `${p.container ?? ""} 沒有就緒檢查，尚未就緒時就可能收到流量。`,
  "sentence.gap.healthChecks.livenessOnly": (p: P) =>
    `${p.container ?? ""} 有存活檢查，但沒有就緒檢查。`,
  "sentence.gap.ingressToHttpRoute.retired": (p: P) =>
    `Ingress ${p.ingress ?? ""} 使用 ${p.class ?? ""}，這個類別的控制器已停止維護。`,
  "sentence.gap.networkPolicyNotEnforced": (p: P) =>
    `叢集不會執行連線規則（NetworkPolicy），所以專案 ${p.namespace ?? ""} 沒有隔離。請聯絡叢集管理員，讓叢集執行這類規則。`,
  "sentence.gap.projectWithoutNetworkPolicy": (p: P) =>
    `專案 ${p.namespace ?? ""} 沒有 NetworkPolicy ${p.policy ?? ""}，叢集中任何副本都能連線到這個專案的服務。`,
  "sentence.gap.podSecurityWarn": (p: P) =>
    `專案 ${p.namespace ?? ""} 沒有 Pod Security 的 warn 標籤，無法指出哪些服務達不到「嚴格」。`,
  "sentence.gap.storeOpen": (p: P) =>
    `叢集中任何副本都能連線到 ${p.namespace ?? ""} 的 ${p.service ?? ""}，讀取其中每個專案的歷史資料。`,
  "sentence.gap.retiredIngressController": (p: P) =>
    `IngressClass ${p.class ?? ""} 的控制器 ${p.controller ?? ""} 已停止維護。`,
  "sentence.gap.danglingRoute.noService": (p: P) =>
    `${p.kind ?? ""} ${p.route ?? ""} 指定的 Service ${words(items(p.services))} 不在這個專案中。`,
  "sentence.gap.danglingRoute.noGateway": (p: P) =>
    `HTTPRoute ${p.route ?? ""} 指定的 Gateway ${words(items(p.gateways))} 不存在。`,
  "sentence.gap.danglingRoute.noParent": (p: P) =>
    `HTTPRoute ${p.route ?? ""} 沒有指定 Gateway，所以收不到任何流量。`,
  "sentence.gap.danglingRoute.notAccepted": (p: P) =>
    `沒有任何 Gateway 接受 HTTPRoute ${p.route ?? ""}${!p.reason || p.reason === "none" ? `` : `（${p.reason ?? ""}）`}，所以收不到任何流量。`,
  "sentence.gap.blockedConnection": (p: P) =>
    `${p.at === "egress" ? `${p.from ?? ""} 的環境變數指向 ${p.to ?? ""}，但 ${p.from ?? ""} 的 NetworkPolicy 不允許連出。` : p.at === "both" ? `${p.from ?? ""} 的環境變數指向 ${p.to ?? ""}，但兩端的 NetworkPolicy 都封鎖了這條連線。` : `${p.from ?? ""} 的環境變數指向 ${p.to ?? ""}，但 ${p.to ?? ""} 的 NetworkPolicy 不允許 ${p.from ?? ""} 連入。`}`,
  "sentence.gap.noNetworkPolicy": (p: P) =>
    `沒有 NetworkPolicy 保護 ${words(items(p.services))}：叢集中任何副本都能連線。NetworkPolicy 要叢集的網路外掛（CNI）支援才會生效。${!p.cuts || p.cuts === "none" ? `` : `隔離後也會封鎖${items(p.cuts)[0] === "published" ? ` ` : ``}${words(items(p.cuts).flatMap((item) => (item === "otherNamespaces" ? [`來自其他 Namespace 的連線`] : item === "outside" ? [`連到叢集外的連線`] : item === "published" ? [`NodePort 與 LoadBalancer 的流量`] : item === "connections" ? [`服務之間的一條連線`] : [])))}。`}`,
  "sentence.gap.volumeWithoutBackup": (p: P) => `磁碟 ${p.claim ?? ""} 沒有備份排程。`,
  "sentence.gap.degradedVolume.degraded": (p: P) =>
    `磁碟 ${p.claim ?? ""} 設定保留 ${p.replicas ?? ""} 份資料複本，目前有 ${p.ready ?? ""} 份可用。`,
  "sentence.gap.degradedVolume.faulted": (p: P) =>
    `磁碟 ${p.claim ?? ""} 沒有可用的資料複本，任何服務都無法掛載。`,
  "sentence.gap.databaseWithoutBackup": (p: P) => `資料庫 ${p.database ?? ""} 沒有備份排程。`,
  "sentence.diagnosis.componentDown.cause.ingressController": (p: P) =>
    `Ingress 控制器 ${p.workload ?? ""} 已停擺：沒有任何就緒的副本。`,
  "sentence.diagnosis.componentDown.cause.certManager": (p: P) =>
    `cert-manager 已停擺：${p.workload ?? ""} 沒有任何就緒的副本。`,
  "sentence.diagnosis.componentDown.cause.clusterDns": (p: P) =>
    `叢集 DNS 已停擺：${p.workload ?? ""} 沒有任何就緒的副本。`,
  "sentence.diagnosis.componentDown.cause.metricsServer": (p: P) =>
    `metrics-server 已停擺：${p.workload ?? ""} 沒有任何就緒的副本。`,
  "sentence.diagnosis.componentDown.why.ingressController": (p: P) =>
    `公開網域的請求由 Ingress 控制器轉給服務。控制器停擺時，${p.domains ?? ""} 個網域和 ${p.services ?? ""} 個服務收不到叢集外部的請求。`,
  "sentence.diagnosis.componentDown.why.certManager": (p: P) =>
    `cert-manager 負責簽發和更新網域的憑證。cert-manager 停止運作時，${p.domains ?? ""} 個網域的憑證無法簽發或更新。瀏覽器會拒絕過期的憑證。`,
  "sentence.diagnosis.componentDown.why.clusterDns": (p: P) =>
    `服務之間靠叢集 DNS 以名稱找到彼這個。DNS 停擺時，以名稱連線其他服務的 ${p.services ?? ""} 個服務都會連線失敗。`,
  "sentence.diagnosis.componentDown.why.metricsServer": () =>
    "metrics-server 負責量測每個副本的用量。metrics-server 停擺時，用量數字無法顯示，自動擴縮也會停止。",
  "sentence.diagnosis.componentDown.fix.ingressController": (p: P) =>
    `${p.workload ?? ""}${!p.namespace || p.namespace === "none" ? `` : `（${p.namespace ?? ""}）`}沒有就緒的副本，從事件和日誌找出原因。`,
  "sentence.diagnosis.componentDown.fix.certManager": (p: P) =>
    `${p.workload ?? ""}${!p.namespace || p.namespace === "none" ? `` : `（${p.namespace ?? ""}）`}沒有就緒的副本，從事件和日誌找出原因。`,
  "sentence.diagnosis.componentDown.fix.clusterDns": (p: P) =>
    `${p.workload ?? ""}${!p.namespace || p.namespace === "none" ? `` : `（${p.namespace ?? ""}）`}沒有就緒的副本，從事件和日誌找出原因。`,
  "sentence.diagnosis.componentDown.fix.metricsServer": (p: P) =>
    `${p.workload ?? ""}${!p.namespace || p.namespace === "none" ? `` : `（${p.namespace ?? ""}）`}沒有就緒的副本，從事件和日誌找出原因。`,
  "sentence.diagnosis.nodeSilent.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} 台伺服器不再向叢集回報狀態。`
      : `伺服器 ${p.node ?? ""} 不再向叢集回報狀態。`,
  "sentence.diagnosis.nodeSilent.why": () =>
    "伺服器未就緒時不會再啟動新的副本。寬限期（預設 5 分鐘）過後，叢集會移除伺服器上的副本，讓副本在其他伺服器重新啟動。",
  "sentence.diagnosis.nodeSilent.fix": (p: P) =>
    Number(p.nodes) > 1
      ? "檢查這些伺服器是否開機、網路是否正常、kubelet 是否在執行。無法恢復的伺服器，先清空（drain）再更換。"
      : `檢查伺服器 ${p.node ?? ""} 是否開機、網路是否正常、kubelet 是否在執行。如果無法恢復，先清空（drain）再更換。`,
  "sentence.diagnosis.nodeNotReady.cause": (p: P) =>
    Number(p.nodes) > 1 ? `${p.nodes ?? ""} 台伺服器未就緒。` : `伺服器 ${p.node ?? ""} 未就緒。`,
  "sentence.diagnosis.nodeNotReady.why": () =>
    "伺服器未就緒時不會再啟動新的副本。寬限期（預設 5 分鐘）過後，叢集會移除伺服器上的副本，讓副本在其他伺服器重新啟動。",
  "sentence.diagnosis.nodeNotReady.fix": (p: P) =>
    Number(p.nodes) > 1
      ? "檢查這些伺服器是否開機、網路是否正常、kubelet 是否在執行。無法恢復的伺服器，先清空（drain）再更換。"
      : `檢查伺服器 ${p.node ?? ""} 是否開機、網路是否正常、kubelet 是否在執行。如果無法恢復，先清空（drain）再更換。`,
  "sentence.diagnosis.nodeMemoryPressure.cause": (p: P) =>
    Number(p.nodes) > 1 ? `${p.nodes ?? ""} 台伺服器記憶體不足。` : `${p.node ?? ""} 記憶體不足。`,
  "sentence.diagnosis.nodeMemoryPressure.why": () => "kubelet 正在停掉副本來釋放記憶體。",
  "sentence.diagnosis.nodeMemoryPressure.fix": () =>
    "停掉或限制最耗記憶體的服務，或替伺服器加記憶體。",
  "sentence.diagnosis.nodeDiskPressure.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} 台伺服器磁碟空間快用完了。`
      : `${p.node ?? ""} 磁碟空間快用完了。`,
  "sentence.diagnosis.nodeDiskPressure.why": () =>
    "kubelet 正在刪除沒用到的映像檔並停掉副本來騰出空間，新的副本無法啟動。",
  "sentence.diagnosis.nodeDiskPressure.fix": () =>
    "刪除不需要的舊日誌或服務磁碟，或擴充伺服器本身的磁碟容量來騰出空間。",
  "sentence.diagnosis.nodePidPressure.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} 台伺服器的行程數快到上限了。`
      : `${p.node ?? ""} 的行程數快到上限了。`,
  "sentence.diagnosis.nodePidPressure.why": () => "新的行程和副本可能無法啟動。",
  "sentence.diagnosis.nodePidPressure.fix": () => "找出開了太多行程的服務，重新啟動或加上限制。",
  "sentence.diagnosis.nodeNetworkUnavailable.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} 台伺服器的副本網路無法使用。`
      : `${p.node ?? ""} 的副本網路無法使用。`,
  "sentence.diagnosis.nodeNetworkUnavailable.why": () => "上面的副本無法連線到其他副本或服務。",
  "sentence.diagnosis.nodeNetworkUnavailable.fix": () => "檢查伺服器上的網路外掛。",
  "sentence.diagnosis.nodeMemoryFull.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} 台伺服器記憶體快滿了（最高 ${p.percent ?? ""}%）。`
      : `${p.node ?? ""} 的記憶體已用 ${p.percent ?? ""}%。`,
  "sentence.diagnosis.nodeMemoryFull.why": (p: P) =>
    p.severity === "fail"
      ? "服務隨時可能因為記憶體不足而停止。"
      : "記憶體用滿時，會停掉部分服務來騰出記憶體。",
  "sentence.diagnosis.nodeMemoryFull.fix": () =>
    "替最耗記憶體的服務設定記憶體上限、停掉用不到的服務，或加記憶體。",
  "sentence.diagnosis.nodeDiskFull.cause": (p: P) =>
    Number(p.nodes) > 1
      ? `${p.nodes ?? ""} 台伺服器磁碟快滿了（最高 ${p.percent ?? ""}%）。`
      : `${p.node ?? ""} 的磁碟已用 ${p.percent ?? ""}%。`,
  "sentence.diagnosis.nodeDiskFull.why": (p: P) =>
    p.severity === "fail"
      ? "叢集即將停掉副本來騰出空間。"
      : "到 90% 時，叢集會開始停掉副本來騰出空間。",
  "sentence.diagnosis.nodeDiskFull.fix": () =>
    "刪除不需要的舊日誌或服務磁碟，或擴充伺服器本身的磁碟容量。",
  "sentence.nodeIssue.notReady": () => "尚未就緒",
  "sentence.nodeIssue.memoryPressure": () => "記憶體不足",
  "sentence.nodeIssue.diskPressure": () => "磁碟空間快用完了",
  "sentence.nodeIssue.networkUnavailable": () => "副本沒有網路",
  "sentence.nodeIssue.memoryFull": (p: P) =>
    Number(p.nodes) > 1
      ? `記憶體最多已使用 ${p.percent ?? ""}%`
      : `記憶體已使用 ${p.percent ?? ""}%`,
  "sentence.nodeIssue.diskFull": (p: P) =>
    Number(p.nodes) > 1 ? `磁碟最多已使用 ${p.percent ?? ""}%` : `磁碟已使用 ${p.percent ?? ""}%`,
  "sentence.nodeIssue.pidPressure": () => "行程數快達到伺服器上限",
  "sentence.nodeIssue.cordoned": () => "不接收新的副本",
  "sentence.nodeIssue.draining": () => "正在移出副本",
  "sentence.nodeIssue.maintenance": () => "維護中",
  "sentence.nodeIssue.reservedMemory": (p: P) =>
    Number(p.nodes) > 1
      ? `記憶體最多已保留 ${p.percent ?? ""}%`
      : `記憶體已保留 ${p.percent ?? ""}%`,
  "sentence.nodeIssue.reservedCpu": (p: P) =>
    Number(p.nodes) > 1 ? `CPU 最多已保留 ${p.percent ?? ""}%` : `CPU 已保留 ${p.percent ?? ""}%`,
  "sentence.trace.dns.ok": (p: P) => `${p.host ?? ""} 可以解析。`,
  "sentence.trace.dns.notFound": (p: P) =>
    `從叢集內無法解析 ${p.host ?? ""}。叢集外的 DNS 仍可能有回應，所以無法確認在叢集外能否解析。`,
  "sentence.trace.dns.unknown": (p: P) => `沒有查詢 ${p.host ?? ""}，或查詢沒有及時回應。`,
  "sentence.trace.address.noStatus": (p: P) =>
    `${p.route ?? ""} 的狀態中還沒有位址，無法和網域的位址比對。`,
  "sentence.trace.address.unresolved": (p: P) =>
    `網域沒有解析出位址，無法和 ${p.route ?? ""} 的位址比對。`,
  "sentence.trace.address.ok": (p: P) => `網域指向 ${p.route ?? ""} 提供服務的位址。`,
  "sentence.trace.address.elsewhere": (p: P) =>
    `網域指向的位址不屬於 ${p.route ?? ""}。如果叢集前面有 CDN 或代理伺服器，回應的會是 CDN 或代理伺服器的位址。`,
  "sentence.trace.controller.classesUnreadable": (p: P) =>
    `無法讀取叢集的 IngressClass，所以無法判斷哪個控制器負責 ${p.route ?? ""}。`,
  "sentence.trace.controller.classMissing": (p: P) =>
    `${p.route ?? ""} 指定的 IngressClass ${p.class ?? ""} 在叢集中不存在。`,
  "sentence.trace.controller.unreadable": (p: P) =>
    `無法讀取叢集的元件，所以無法判斷 ${p.route ?? ""} 的 Ingress 控制器是否在執行。`,
  "sentence.trace.controller.notRecognised": (p: P) =>
    `無法辨識負責 ${p.route ?? ""} 的 Ingress 控制器${!p.controller || p.controller === "none" ? "" : ` ${p.controller ?? ""}`}，所以無法判斷控制器是否在執行。`,
  "sentence.trace.controller.ok": (p: P) => `Ingress 控制器 ${p.workload ?? ""} 有就緒的副本。`,
  "sentence.trace.controller.down": (p: P) =>
    `Ingress 控制器 ${p.workload ?? ""} 沒有就緒的副本，所以沒有任何元件處理 ${p.route ?? ""}。`,
  "sentence.trace.certificate.defaultCertificate": (p: P) =>
    `${p.route ?? ""} 為 ${p.host ?? ""} 開啟了 HTTPS，但沒有指定機密變數，控制器可能會使用自己的預設憑證。`,
  "sentence.trace.certificate.ok": (p: P) =>
    `${p.host ?? ""} 的憑證已簽發${!p.until || p.until === "none" ? `` : `，有效期限到 ${p.until ?? ""}`}。`,
  "sentence.trace.certificate.notReady": (p: P) =>
    `${p.host ?? ""} 的憑證 ${p.certificate ?? ""} 尚未簽發${!p.reason || p.reason === "none" ? `` : `（${p.reason ?? ""}）`}。`,
  "sentence.trace.certificate.issuing": (p: P) =>
    `cert-manager 正在為 ${p.host ?? ""} 簽發憑證 ${p.certificate ?? ""}。`,
  "sentence.trace.certificate.pending": (p: P) =>
    `${p.host ?? ""} 的憑證 ${p.certificate ?? ""} 尚未回報簽發結果。`,
  "sentence.trace.certificate.unreadable": (p: P) =>
    `無法讀取專案的機密變數，所以無法檢查機密變數 ${p.secret ?? ""} 中 ${p.host ?? ""} 的憑證。`,
  "sentence.trace.certificate.notChecked": (p: P) =>
    `機密變數 ${p.secret ?? ""} 存在，但沒有檢查裡面是否有 ${p.host ?? ""} 的有效憑證。`,
  "sentence.trace.certificate.secretMissing": (p: P) =>
    `${p.route ?? ""} 指定機密變數 ${p.secret ?? ""} 為 ${p.host ?? ""} 的憑證來源，但專案中沒有這個機密變數。控制器可能改用預設憑證。無法確認實際使用的是哪一張。`,
  "sentence.trace.route.noStatus": (p: P) =>
    `尚未有任何元件寫入 ${p.route ?? ""} 的狀態，無法得知是否已生效。`,
  "sentence.trace.route.ok": (p: P) => `控制器已回報 ${p.route ?? ""} 的位址。`,
  "sentence.trace.route.accepted": (p: P) => `Gateway 已接受 ${p.route ?? ""}。`,
  "sentence.trace.route.notAccepted": (p: P) =>
    `${p.route ?? ""} 的流量入口回報 ${p.condition ?? ""} ${p.reason ?? ""}，請求無法通過。`,
  "sentence.trace.service.unreadable": (p: P) =>
    `無法讀取專案的私有位址（Service），所以無法檢查 ${p.endpoint ?? ""}。`,
  "sentence.trace.service.missing": (p: P) =>
    `找不到名為 ${p.endpoint ?? ""} 的私有位址（Service）。`,
  "sentence.trace.service.portMissing": (p: P) =>
    `私有位址 ${p.endpoint ?? ""} 沒有連接埠 ${p.port ?? ""}。`,
  "sentence.trace.service.selectsOther": (p: P) =>
    `私有位址 ${p.endpoint ?? ""} 把流量轉送到其他副本，而不是 ${p.service ?? ""} 的副本。`,
  "sentence.trace.service.ok": (p: P) =>
    `私有位址 ${p.endpoint ?? ""} 把流量轉送到 ${p.service ?? ""}。`,
  "sentence.trace.targetPort.unknown": (p: P) =>
    `無法讀取容器，所以沒有檢查 ${p.endpoint ?? ""} 轉送到的連接埠。`,
  "sentence.trace.targetPort.notReached": (p: P) =>
    `未檢查：${p.endpoint ?? ""} 沒有符合的連接埠。`,
  "sentence.trace.targetPort.mismatch": (p: P) =>
    `${p.endpoint ?? ""} 把流量轉送到連接埠 ${p.targetPort ?? ""}，但容器沒有宣告這個連接埠${!p.ports || p.ports === "none" ? "" : `，宣告的是 ${p.ports ?? ""}`}。`,
  "sentence.trace.targetPort.undeclared": (p: P) =>
    `容器沒有宣告任何連接埠，無法得知容器是否在 ${p.endpoint ?? ""} 轉送到的連接埠上監聽。`,
  "sentence.trace.targetPort.ok": (p: P) => `${p.endpoint ?? ""} 把流量轉送到容器宣告的連接埠。`,
  "sentence.trace.ready.scaledToZero": (p: P) => `${p.service ?? ""} 的副本數設為 0。`,
  "sentence.trace.ready.ok": (p: P) =>
    `${p.service ?? ""} 有 ${p.ready ?? ""}/${p.pods ?? ""} 個副本就緒。`,
  "sentence.trace.ready.starting": (p: P) => `${p.service ?? ""} 正在啟動，還沒有就緒的副本。`,
  "sentence.trace.ready.noneReady": (p: P) => `${p.service ?? ""} 沒有任何就緒的副本。`,
  "sentence.diagnosis.unreachable.cause.ingressClassMissing": (p: P) =>
    `送到 ${p.route ?? ""} 網域的請求無法到達 ${p.service ?? ""}：路由指定的 IngressClass ${p.class ?? ""} 在叢集中不存在。`,
  "sentence.diagnosis.unreachable.why.ingressClassMissing": () =>
    "Ingress 控制器只處理自己類別的 Ingress。缺少這個類別時，就沒有控制器會處理這個 Ingress。",
  "sentence.diagnosis.unreachable.fix.ingressClassMissing": (p: P) =>
    `把 ${p.route ?? ""} 改用叢集中現有的類別，或安裝 ${p.class ?? ""} 的控制器。`,
  "sentence.diagnosis.unreachable.cause.controllerDown": (p: P) =>
    `送到 ${p.route ?? ""} 網域的請求無法到達 ${p.service ?? ""}：Ingress 控制器 ${p.workload ?? ""} 沒有就緒的副本。`,
  "sentence.diagnosis.unreachable.why.controllerDown": () =>
    "Ingress 控制器負責把網域的請求帶進叢集。控制器沒有任何就緒的副本時，這些請求就得不到回應。",
  "sentence.diagnosis.unreachable.fix.controllerDown": (p: P) =>
    `${p.workload ?? ""}${!p.namespace || p.namespace === "none" ? `` : `（${p.namespace ?? ""}）`}沒有就緒的副本，從事件和日誌找出原因。`,
  "sentence.diagnosis.unreachable.cause.certificateNotReady": (p: P) =>
    `${p.host ?? ""} 的 HTTPS 連線失敗：憑證 ${p.certificate ?? ""} 尚未簽發${!p.reason || p.reason === "none" ? `` : `（${p.reason ?? ""}）`}。`,
  "sentence.diagnosis.unreachable.why.certificateNotReady": (p: P) =>
    `cert-manager 簽發憑證後，才會寫進機密變數 ${p.secret ?? ""}。在那之前，控制器會改用預設憑證，瀏覽器會拒絕。`,
  "sentence.diagnosis.unreachable.fix.certificateNotReady": (p: P) =>
    `檢視憑證 ${p.certificate ?? ""} 的狀態和事件，找出還沒簽發的原因。`,
  "sentence.diagnosis.unreachable.cause.backendPortMissing": (p: P) =>
    `通往 ${p.service ?? ""} 的路由指定了連接埠 ${p.port ?? ""}，但私有位址 ${p.endpoint ?? ""} 沒有這個連接埠。`,
  "sentence.diagnosis.unreachable.why.backendPortMissing": () =>
    "路由會以編號或名稱，把流量轉送到私有位址的某個連接埠。私有位址沒有的連接埠收不到任何流量。",
  "sentence.diagnosis.unreachable.fix.backendPortMissing": (p: P) =>
    `讓路由指向 ${p.endpoint ?? ""} 有的連接埠，或在 ${p.endpoint ?? ""} 加上連接埠 ${p.port ?? ""}。`,
  "sentence.diagnosis.unreachable.cause.selectsOther": (p: P) =>
    `通往 ${p.service ?? ""} 的路由把流量轉送到 ${p.endpoint ?? ""}，但 ${p.endpoint ?? ""} 會轉送到其他副本，而不是 ${p.service ?? ""} 的副本。`,
  "sentence.diagnosis.unreachable.why.selectsOther": () =>
    "私有位址只會把流量轉送到標籤符合 selector 的副本。",
  "sentence.diagnosis.unreachable.fix.selectsOther": (p: P) =>
    `修改 ${p.endpoint ?? ""} 的 selector，讓 selector 符合 ${p.service ?? ""} 的標籤，或讓路由改指向 ${p.service ?? ""} 自己的私有位址。`,
  "sentence.gap.databaseWithoutOperator.s3": (p: P) =>
    `${p.service ?? ""} 直接執行 ${p.software ?? ""}，沒有 operator 管理，磁碟也沒有備份排程。${p.operator ?? ""} 管理的資料庫可以備份到 S3、執行多個副本，並在故障時自動切換。新資料庫是空的，請先匯出資料再匯入。${p.tool ? `${p.service ?? ""} 由 ${p.tool} 管理，請在 ${p.tool} 的設定裡修改。` : ""}`,
  "sentence.gap.databaseWithoutOperator.dragonfly": (p: P) =>
    `${p.service ?? ""} 直接執行 ${p.software ?? ""}，沒有 operator 管理，磁碟也沒有備份排程。${p.operator ?? ""} 執行的是 Dragonfly，可以把快照存到磁碟、執行多個副本，並在故障時自動切換。Redis 用戶端可以直接連線。新資料庫是空的，請把需要的資料複製過去。${p.tool ? `${p.service ?? ""} 由 ${p.tool} 管理，請在 ${p.tool} 的設定裡修改。` : ""}`,
  "sentence.gap.ephemeralData.none": (p: P) =>
    `${p.container ?? ""} 把 ${p.software ?? ""} 資料存在 ${p.path ?? ""}，但這個路徑不在磁碟上，每次更換副本都會遺失資料。`,
  "sentence.gap.ephemeralData.statefulSet": (p: P) =>
    `${p.container ?? ""} 把 ${p.software ?? ""} 資料存在 ${p.path ?? ""}，但這個路徑沒有會保留資料的磁碟，每次更換副本都會遺失資料。這個服務建立後就不能再新增磁碟。請先匯出資料、刪除服務，再重新建立，並把磁碟掛載到 ${p.path ?? ""}。`,
  "sentence.gap.ephemeralData.ephemeral": (p: P) =>
    `${p.container ?? ""} 把 ${p.software ?? ""} 資料存在 ${p.path ?? ""} 的暫存磁碟上。更換副本時，磁碟和裡面的資料會一起刪除。`,
}
