<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/cover-zh-TW-dark.avif">
  <img alt="Zeabur 開源版：沒有 DevOps，也能放心讓 AI 部署。下方是面板上的部署紀錄，每個舊版本都有回滾按鈕。" src="docs/images/cover-zh-TW-light.avif">
</picture>

<!-- Language names are written in their own script. -->
<!-- vale ZeaburZhTW.Script = NO -->
[English](README.md) · **繁體中文** · [简体中文](README.zh-CN.md)
<!-- vale ZeaburZhTW.Script = YES -->

# Zeabur 開源版

**沒有 DevOps，也能放心讓 AI 部署**。用 Claude Code 或 Codex 把服務部署到你的主機，它改了什麼，在 Zeabur 開源版的面板上都看得到。服務出錯時，面板會寫出原因和處理方式，也能回滾到先前的部署。一台主機就能開始，也不用先學 Kubernetes。

## 用 AI 安裝

把提示詞貼到 Claude Code 或 Codex，AI 會先列出安裝計畫，等你同意才動手。

```text
讀 https://oss.zeabur.com/zh-TW/prompts/vps-cluster.md，把 Zeabur 開源版裝到我的主機上。
如果我還沒有主機，先照 https://oss.zeabur.com/zh-TW/prompts/create-hosts.md 報價給我；如果主機已經裝好 Kubernetes，改照 https://oss.zeabur.com/zh-TW/docs/zeabur/install/existing-cluster.md 安裝。
每次改動之前先告訴我要做什麼，等我同意。建立管理員帳號的連結交給我，不要自己開啟。
```

AI 會做哪些事、哪些要由你來做，見[交給 Agent 安裝或搬家](https://oss.zeabur.com/zh-TW/docs/zeabur/install/agent/)。

## 自己動手安裝

- 有一台全新的 Linux 主機：[用 Zeatend 安裝](https://oss.zeabur.com/zh-TW/docs/zeabur/install/one-command/)
- 已經在跑 Kubernetes 叢集：[把 Zeabur 開源版裝進既有叢集](https://oss.zeabur.com/zh-TW/docs/zeabur/install/existing-cluster/)
- 只想在自己的電腦上看叢集，不在叢集裡裝任何東西：[Zeabur Desktop](https://oss.zeabur.com/zh-TW/docs/zeabur/install/desktop/)

主機是你的，費用直接付給主機商，升級和備份也由你或你的團隊負責。Zeabur 開源版裝在 Kubernetes 上，這是在一台或多台主機上執行容器的開源系統，全新的主機會由 Zeatend 先裝好 Kubernetes。

## 能幫你做什麼

**部署**

- **從現有的程式碼開始**：[推上 GitHub](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/git/) 就自動建置並上線，也能匯入 [Docker Compose](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/compose/)、使用[映像檔](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/image/)或[上傳資料夾](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/upload/)。
- **應用程式和資料庫**：從[範本](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/templates/)部署 n8n 這類應用程式，或建立 PostgreSQL、MySQL 等[資料庫](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/)。
- **網域和 HTTPS**：綁好[網域](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/)後，憑證會自動申請並更新。

**維運**

- **查看服務出錯的原因**：服務頁會寫出[哪裡出錯、該怎麼處理](https://oss.zeabur.com/zh-TW/docs/zeabur/cluster/diagnosis/)，也能把診斷複製到 AI 對話接著問。
- **進一步檢查**：在瀏覽器看[日誌、開終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)，並比較 CPU 和記憶體的用量與上限。
- **和同事一起管理**：用連結[邀請成員](https://oss.zeabur.com/zh-TW/docs/zeabur/cluster/members/)，再替每個專案分別選每個人的權限。

**復原**

- **新版有問題就回滾**：從[部署紀錄](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/restart-rollback/)選一個舊版本，看過會改什麼再套用。
- **從備份還原資料**：[資料庫和檔案](https://oss.zeabur.com/zh-TW/docs/zeabur/cluster/backups/)可以依排程備份到 S3。
- **主機故障時服務會移走**：把[三台主機組成叢集](https://oss.zeabur.com/zh-TW/docs/zeabur/cluster/nodes/)後，其中一台故障時，資料不在那台主機磁碟上的服務會移到另外兩台。

<table>
<tr>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-home-dark.avif"><img src="docs/images/readme-home-light.avif" alt="首頁：整個叢集需要處理的事，依問題來源分組"></picture><br><b>需要你處理的事</b>：所有專案的問題集中在一頁，依來源分組。</td>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-project-dark.avif"><img src="docs/images/readme-project-light.avif" alt="專案畫成一張圖，有服務、資料庫和它們之間的連線"></picture><br><b>每個專案一頁</b>：用圖或清單看服務，還有需要注意的事和最近的變化。</td>
</tr>
<tr>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-diagnosis-dark.avif"><img src="docs/images/readme-diagnosis-light.avif" alt="一個一直當掉的服務：用白話說明原因和該怎麼做"></picture><br><b>用白話說明問題</b>：告訴你原因、該怎麼做，並附上依據。</td>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-rollout-dark.avif"><img src="docs/images/readme-rollout-light.avif" alt="正在更新的服務，有用量，以及一個瀏覽器打不開的網域"></picture><br><b>更新、用量和網域</b>：更新到哪一步、CPU 和記憶體的用量與上限，以及每個網域能不能打開。</td>
</tr>
<tr>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-database-dark.avif"><img src="docs/images/readme-database-light.avif" alt="PostgreSQL 資料庫：狀態、只有一個執行個體又沒有備份的警告，以及連線方式"></picture><br><b>資料庫</b>：附上連線資訊，沒有備援時會提醒你。</td>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-cluster-dark.avif"><img src="docs/images/readme-cluster-light.avif" alt="叢集頁：Kubernetes 版本已停止支援，主機的記憶體和磁碟快用完"></picture><br><b>叢集</b>：Kubernetes 支援期限、主機記憶體和磁碟不足的警告、備份、通知和元件。</td>
</tr>
</table>

<sub>截圖取自內建的示範資料（`cargo run -p zeabur-api --example demo`），由 `scripts/docs-shots.sh readme` 拍攝，畫面是英文版。</sub>

## 其他使用方式

`zeaburctl ui` 會用你的 kubeconfig（`kubectl` 連到叢集用的設定檔）在瀏覽器打開 Zeabur 開源版，見 [zeaburctl](https://oss.zeabur.com/zh-TW/docs/zeabur/reference/zeaburctl/)。

已經裝好 Zeabur 開源版，想讓 Agent 使用時，請加入 `zeabur-oss` skill，這個儲存庫只有這一個 skill：

```sh
npx skills add zeabur-oss/zeabur
```

[發行檔與驗證](https://oss.zeabur.com/zh-TW/docs/zeabur/reference/releases/)說明每個版本包含哪些檔案，以及怎麼驗證。

## 從原始程式碼建置

下面的指令會下載原始程式碼，進入備好所有建置工具的 [Nix](https://nixos.org) 開發環境，再建置並啟動 Zeabur 開源版：

```sh
git clone https://github.com/zeabur-oss/zeabur && cd zeabur
nix develop
./scripts/build-ui.sh
ZEABUR_UI_DIST="$PWD/web/dist" cargo build --release --locked -p zeaburctl
./target/release/zeaburctl ui                  # 要用其他 context 時加上 --context <name>
```

`zeaburctl ui` 會監聽本機的隨機連接埠並打開瀏覽器，每個要求都用你目前的 kubeconfig context 發出。

## 參與開發

- [參與開發](CONTRIBUTING.md)：開發環境、檢查、相依套件政策和測試（英文）。
- [開發者文件](docs/internal/)：crate、測試、用語和發行（英文）。
- [`docs/`](docs/) 是文件的原始檔。這裡的頁面會發布到 [oss.zeabur.com](https://oss.zeabur.com/zh-TW/docs/zeabur/)。

## 授權

Apache-2.0。提交貢獻時須遵守 [Developer Certificate of Origin](DCO)。第三方內容的授權和聲明，見[英文版 README](README.md#license-and-credits)。
