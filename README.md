# Codex CLI Proxy to Claude

版本 0.2.6。通过本机已登录的 Codex CLI 提供 Anthropic Messages API，可供 Claude Code 和兼容的 SDK 调用。

## Windows 快速开始

从项目根目录运行：

```powershell
cargo build --release --bin codex-proxy
.\target\release\codex-proxy.exe --port 8787
```

默认监听 127.0.0.1，随机生成 API key。启动时输出完整的连接地址、端口和 key。指定自定义 key：

```powershell
.\target\release\codex-proxy.exe --port 8787 --key my-local-key
```

另开一个 PowerShell 窗口，将 key 替换为启动时显示的值。

```powershell
$env:ANTHROPIC_BASE_URL = "http://127.0.0.1:8787"
$env:ANTHROPIC_AUTH_TOKEN = "my-local-key"
claude
```

macOS / Linux 同样使用：

```bash
cargo build --release --bin codex-proxy
./target/release/codex-proxy --port 8787 --key my-local-key
export ANTHROPIC_BASE_URL=http://127.0.0.1:8787
export ANTHROPIC_AUTH_TOKEN=my-local-key
claude
```

先安装并登录 Codex CLI，可用 `codex login`。模型列表读取本机 Codex 的可用模型。代理未配置固定模型时，客户端可通过 `model` 选择列表中的 Codex 模型，原有 Claude 别名使用 Codex 默认值。CLI 的 `--model` 和桌面设置中的模型字段可以固定后端模型。

Claude Code 可用 `/model` 或 `ANTHROPIC_MODEL` 选择模型。已设置的 `ANTHROPIC_MODEL` 会覆盖为新会话保存的默认模型。客户端工具的授权由 Claude Code 管理。代理调用 Codex 时使用只读沙箱，并关闭非交互进程的审批提示。Codex 自身的默认配置可通过代理服务运行用户的 `$CODEX_HOME/config.toml` 管理，未设置 `CODEX_HOME` 时使用该用户的 `~/.codex/config.toml`。

客户端可在 Codex 模型 ID 后附加 `[1m]`。代理按原始模型 ID 查找并调用 Codex，实际上下文容量由 Codex 决定。序列化后的提示词超过 1,048,576 字符时，接口返回 HTTP 400。可在 Claude Code 中使用 `/compact` 或开启新会话。

## 桌面版

```bash
cargo build --release --features desktop --bin codex-proxy-desktop
```

Windows 双击 target/release/codex-proxy-desktop.exe。macOS / Linux 运行 target/release/codex-proxy-desktop。

- 深色主题、服务状态、地址及版本显示。
- 安装、启动、停止、卸载用户级后台服务。
- 自定义监听地址、端口、Codex 路径、模型、并发、超时及 key。
- 复制地址、key 或 Claude Code settings.json 的 env 配置。
- 关闭窗口隐藏至托盘，托盘菜单可打开、启停和退出桌面程序。
- Windows 托盘双击打开窗口。macOS 点击打开窗口。Linux 使用托盘菜单打开。
- 仅修改代理参数时才会优雅重启正在运行的后台服务，启动失败时恢复原配置。
- 实时活动栏显示活动请求数、请求速率、数据速率及 Token 速率。Token 用量在每次 Codex 请求完成后更新。

后台服务使用当前用户身份访问本机 Codex 登录与配置。Windows 使用 Task Scheduler 登录任务，macOS 使用 LaunchAgent，Linux 使用 systemd user unit。安装后应保持桌面程序路径固定。Linux 桌面版需要 GTK3、libayatana-appindicator 兼容库和系统托盘支持。

桌面版配置位于用户本地数据目录的 CodexCliProxy2Claude/config.json。服务启动错误会写入同目录 service-error.log。

## CLI 参数

| 参数 | 默认值 |
| --- | --- |
| --host | 127.0.0.1 |
| --port | 8787，使用 0 自动分配端口 |
| --key | 随机生成，或 CODEX_PROXY_KEY 环境变量 |
| --codex | codex（PATH 查找） |
| --model | Codex 默认模型 |
| --concurrency | 4 |
| --timeout | 600 秒 |

使用 `codex-proxy --version` 或 `--help` 查看版本和帮助。

## API

- GET /health
- GET /metrics (authenticated; per-process request and usage statistics)
- GET /v1/models
- GET /v1/models/{model_id}
- POST /v1/messages
- POST /v1/messages/count_tokens

支持 x-api-key 和 Authorization: Bearer 鉴权、聊天历史、系统提示、文本响应、tool_use、tool_result、SSE。当前实现为每个 API 请求启动一个临时 Codex exec 过程，通过结构化输出映射到 Anthropic 内容块。SSE 在 Codex 完成后发送内容块，等待期间保持连接。Token count 为估算值，max_tokens 通过提示词传递。图片、文档等多模态输入及 Anthropic 专有服务器工具尚未实现。

## 版本维护

Cargo.toml 的 package.version 为 CLI、桌面界面和健康检查的统一版本来源。版本变更同步记录于 CHANGELOG.md，Cargo.lock 随版本提交。

Windows 的通知区域通过托盘图标上的数字显示活动请求数，悬停与主窗口底部显示详细统计。设置弹窗支持 English / 中文与 Light / Dark / Auto。


## 自动发布与更新

推送 main 分支时，GitHub Actions 从 Cargo.toml 读取版本，构建 Windows x64、macOS Intel/Apple Silicon、Linux x64/ARM64 的 CLI 和桌面版。新版本所有构建成功后发布对应 v 标签、Release 与 SHA-256 校验文件。同一版本的后续提交跳过重复发布。

下载对应系统的可执行文件后，可自由重命名。macOS/Linux 下载的二进制需要赋予执行权限（chmod +x）。Linux 桌面版依赖 GTK3 与 AppIndicator。

桌面版默认启动时及每 30 分钟后台检测更新，可在设置中关闭自动更新或手动检查。下载与校验在后台进行，服务空闲后优雅退出并升级，成功后恢复服务和窗口显示状态。CLI 使用 `codex-proxy --check-update` 查询版本，使用 `codex-proxy --update` 安装更新。


## 安装包

每个 Release 同时提供绿色版独立 CLI / 桌面程序及安装包。

| 系统 | 安装包 |
| --- | --- |
| Windows x64 | `codex-proxy-setup-x86_64-pc-windows-msvc.exe`（当前用户安装，含 CLI、桌面、开始菜单、卸载程序） |
| macOS Intel / ARM64 | 对应架构的 `.dmg`，将 Codex Proxy.app 拖入 Applications |
| Linux x64 / ARM64 | 对应架构的 `.deb`，使用 `sudo apt install ./codex-proxy-*.deb` 安装 |

Windows 安装版和可写目录中的绿色版支持原有应用内更新。macOS 应用包通过 DMG 更新，Linux DEB 通过系统软件包管理器更新。macOS 安装包采用 ad-hoc 签名，尚未进行 Apple Developer ID 公证。

设置中的启动选项包括开机登录时启动应用、静默启动到托盘及应用启动时自动运行服务。
