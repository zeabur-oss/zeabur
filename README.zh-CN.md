<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/cover-zh-CN-dark.avif">
  <img alt="Zeabur 开源版：没有 DevOps，也能放心让 AI 部署。下方是面板上的部署记录，每个旧版本都有回滚按钮。" src="docs/images/cover-zh-CN-light.avif">
</picture>

<!-- Language names are written in their own script. -->
<!-- vale ZeaburZhCN.Script = NO -->
[English](README.md) · [繁體中文](README.zh-TW.md) · **简体中文**
<!-- vale ZeaburZhCN.Script = YES -->

# Zeabur 开源版

**没有 DevOps，也能放心让 AI 部署**。用 Claude Code 或 Codex 把服务部署到你的服务器，它改了什么，在 Zeabur 开源版的面板上都能看到。服务出错时，面板会写出原因和处理方式，也能回滚到之前的部署。一台服务器就能开始，也不用先学 Kubernetes。

## 用 AI 安装

把提示词粘贴到 Claude Code 或 Codex，AI 会先列出安装计划，等你同意才动手。

```text
读 https://oss.zeabur.com/zh-CN/prompts/vps-cluster.md，把 Zeabur 开源版装到我的服务器上。
如果我还没有服务器，先按 https://oss.zeabur.com/zh-CN/prompts/create-hosts.md 给我报价；如果服务器上已经有 Kubernetes，改按 https://oss.zeabur.com/zh-CN/docs/zeabur/install/existing-cluster.md 安装。
每次改动之前先告诉我要做什么，等我同意。创建管理员账号的链接交给我，不要自己打开。
```

AI 会做哪些事、哪些要由你来做，见[交给 Agent 安装或迁移](https://oss.zeabur.com/zh-CN/docs/zeabur/install/agent/)。

## 自己动手安装

- 有一台全新的 Linux 服务器：[用 Zeatend 安装](https://oss.zeabur.com/zh-CN/docs/zeabur/install/one-command/)
- 已经在运行 Kubernetes 集群：[将 Zeabur 开源版安装到已有集群](https://oss.zeabur.com/zh-CN/docs/zeabur/install/existing-cluster/)
- 只想在自己的电脑上查看集群，不在集群里安装任何东西：[Zeabur Desktop](https://oss.zeabur.com/zh-CN/docs/zeabur/install/desktop/)

服务器是你的，费用直接付给云厂商，升级和备份也由你或你的团队负责。Zeabur 开源版运行在 Kubernetes 上，这是在一台或多台服务器上运行容器的开源系统，全新的服务器会由 Zeatend 先装好 Kubernetes。

## 能帮你做什么

**部署**

- **从现有的代码开始**：[推送到 GitHub](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/git/) 就自动构建并上线，也能导入 [Docker Compose](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/compose/)、使用[镜像](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/image/)或[上传文件夹](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/upload/)。
- **应用和数据库**：从[模板](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/templates/)部署 n8n 这类应用，或创建 PostgreSQL、MySQL 等[数据库](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/)。
- **域名和 HTTPS**：绑定[域名](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/)后，证书会自动申请和续期。

**运维**

- **查看服务出错的原因**：服务页会写出[哪里出错、该怎么处理](https://oss.zeabur.com/zh-CN/docs/zeabur/cluster/diagnosis/)，也能把诊断复制到 AI 对话里接着问。
- **进一步排查**：在浏览器里看[日志、开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)，并对比 CPU 和内存的用量与上限。
- **和同事一起管理**：用链接[邀请成员](https://oss.zeabur.com/zh-CN/docs/zeabur/cluster/members/)，再给每个项目分别选每个人的权限。

**恢复**

- **新版有问题就回滚**：从[部署记录](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/restart-rollback/)选一个旧版本，先查看会改动什么，再应用。
- **从备份恢复数据**：[数据库和文件](https://oss.zeabur.com/zh-CN/docs/zeabur/cluster/backups/)可以按计划备份到 S3。
- **服务器故障时服务会迁走**：把[三台服务器组成集群](https://oss.zeabur.com/zh-CN/docs/zeabur/cluster/nodes/)后，其中一台故障时，数据不在那台服务器磁盘上的服务会移到另外两台。

<table>
<tr>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-home-dark.avif"><img src="docs/images/readme-home-light.avif" alt="首页：整个集群需要处理的事，按问题来源分组"></picture><br><b>需要你处理的事</b>：所有项目的问题集中在一页，按来源分组。</td>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-project-dark.avif"><img src="docs/images/readme-project-light.avif" alt="项目画成一张图，有服务、数据库和它们之间的连接"></picture><br><b>每个项目一页</b>：用图或列表看服务，还有需要注意的事和最近的变化。</td>
</tr>
<tr>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-diagnosis-dark.avif"><img src="docs/images/readme-diagnosis-light.avif" alt="一个反复崩溃的服务：说明原因和处理方法"></picture><br><b>说清楚问题</b>：告诉你原因、该怎么做，并附上依据。</td>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-rollout-dark.avif"><img src="docs/images/readme-rollout-light.avif" alt="正在更新的服务，有用量，以及一个浏览器打不开的域名"></picture><br><b>更新、用量和域名</b>：更新到哪一步、CPU 和内存的用量与上限，以及每个域名能不能打开。</td>
</tr>
<tr>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-database-dark.avif"><img src="docs/images/readme-database-light.avif" alt="PostgreSQL 数据库：状态、只有一个实例又没有备份的警告，以及连接方式"></picture><br><b>数据库</b>：附上连接信息，没有备用实例时会提醒你。</td>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-cluster-dark.avif"><img src="docs/images/readme-cluster-light.avif" alt="集群页：Kubernetes 版本已停止支持，服务器的内存和磁盘快用完"></picture><br><b>集群</b>：Kubernetes 支持期限、服务器内存和磁盘不足的警告、备份、通知和组件。</td>
</tr>
</table>

<sub>截图取自内置的演示数据（`cargo run -p zeabur-api --example demo`），由 `scripts/docs-shots.sh readme` 拍摄，界面是英文版。</sub>

## 其他使用方式

`zeaburctl ui` 会用你的 kubeconfig（`kubectl` 连接集群用的配置文件）在浏览器里打开 Zeabur 开源版，见 [zeaburctl](https://oss.zeabur.com/zh-CN/docs/zeabur/reference/zeaburctl/)。

已经装好 Zeabur 开源版，想让 Agent 使用时，请添加 `zeabur-oss` skill，这个仓库只有这一个 skill：

```sh
npx skills add zeabur-oss/zeabur
```

[发行文件与验证](https://oss.zeabur.com/zh-CN/docs/zeabur/reference/releases/)说明每个版本包含哪些文件，以及如何验证。

## 从源码构建

下面的命令会下载源码，进入备好所有构建工具的 [Nix](https://nixos.org) 开发环境，然后构建并启动 Zeabur 开源版：

```sh
git clone https://github.com/zeabur-oss/zeabur && cd zeabur
nix develop
./scripts/build-ui.sh
ZEABUR_UI_DIST="$PWD/web/dist" cargo build --release --locked -p zeaburctl
./target/release/zeaburctl ui                  # 要用其他 context 时加上 --context <name>
```

`zeaburctl ui` 会监听本机的随机端口并打开浏览器，每个请求都用你当前的 kubeconfig context 发出。

## 参与开发

- [参与开发](CONTRIBUTING.md)：开发环境、检查、依赖策略和测试（英文）。
- [开发者文档](docs/internal/)：crate、测试、用语和发布（英文）。
- [`docs/`](docs/) 是文档的源文件。这里的页面会发布到 [oss.zeabur.com](https://oss.zeabur.com/zh-CN/docs/zeabur/)。

## 许可证

Apache-2.0。提交贡献时须遵守 [Developer Certificate of Origin](DCO)。第三方内容的许可证和声明，见[英文版 README](README.md#license-and-credits)。
