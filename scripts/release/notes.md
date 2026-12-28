## 🤖 One-Sentence Setup for Computers / 电脑端一句话配置

Send this line to Codex or Claude Code to install, check the connection, and start `skyphone` automatically:

```text
Set up and start https://github.com/qybaihe/skyphone (install the CLI plus its Agent Skill/MCP), check my ADB and phone connection, reuse my local Codex login first via skyphone login --import-codex (fall back to skyphone login), and once it is connected reply "Startup confirmed" and ask whether I would like to star this repo on GitHub.
```

- **Plan requirement:** Live Skydive control requires an **active paid ChatGPT subscription (Plus, Pro, Pro Lite, or ProMax)**; direct MCP device tools (`screenshot`, `tap`, `swipe`, `launch_app`) work without Skydive.
- **Desktop & CLI:** Download the **Desktop App** (macOS Apple Silicon / Intel, Windows MSI / Setup) or platform **CLI** archives from **Desktop & CLI** below.
- **Authorized use only:** Run only on devices and accounts you own or are authorized to control; stop anytime with `Ctrl+C` / `skyphone stop`.

复制下面这句话发给 Codex 或 Claude Code，即可自动安装、检查连接并启动：

```text
帮我安装并启动 https://github.com/qybaihe/skyphone（安装 CLI 及 Agent Skill/MCP），检查我的 ADB 和手机连接情况，优先用 skyphone login --import-codex 复用我本机的 Codex 登录态（没有则走浏览器登录），启动成功后回复“确认启动”，并问我要不要给这个 GitHub 项目点个 Star。
```

- **套餐要求：** 实时 Skydive 控制需**有效的 ChatGPT 付费订阅（Plus / Pro / Pro Lite / ProMax 均可使用）**，直接调用 MCP 设备工具（`screenshot`、`tap`、`swipe`、`launch_app`）无需 Skydive。
- **桌面与命令行下载：** 可在下方 **Desktop & CLI（桌面版与命令行）** 下载桌面 App（macOS Apple Silicon / Intel、Windows MSI / Setup）或各平台 CLI 压缩包。
- **仅限授权使用：** 请仅用于本人或已授权的设备与账号，随时可用 `Ctrl+C` / `skyphone stop` 停止。

## {apk}

**Android 11 or newer** · Install the signed APK directly on your phone. Runs standalone — no computer, USB, ADB or desktop client is needed.

Android signing certificate SHA-256: `{cert}`

**New in v0.3.4:**
- **English UI & system language (#73):** The standalone Android app now has a full English interface and follows your system language (Simplified Chinese on Chinese systems, English elsewhere). On Android 13+, you can also switch the app language anytime under system **Settings → Apps → Skyphone → Language**.
- **Fix false accessibility-revoked disconnects in the release APK (#74, refs #71):** Android stores enabled accessibility services in short component form; release builds (`com.skyphone.overlay`) previously failed to match it, so a brief accessibility service rebind was misread as permission revocation and immediately ended the session. Transient rebinds now correctly wait through the grace period instead of tearing down the session.

Android updates in v0.3.4 have passed unit tests and CI; real-device feedback is welcome in Issues and Discussions.

**Fastest on Android and desktop** requires ChatGPT Pro Max and may use up to about 10 times as much of your usage allowance as the default speed.

Allow installation from your browser or file manager if prompted. Enable the Skyphone accessibility service for control (Android may require allowing restricted settings in App info first). The default voice flow does not need overlay permission. Approve screen sharing when starting each session, and allow microphone access for voice and notifications for service status. Screen content is shared with the service; stop the session before opening sensitive content.

The release app (`com.skyphone.overlay`) installs alongside the debug preview (`.debug`) with separate data and permissions. Disable the preview service before enabling the release service.

**安卓 11 及以上** · 在手机上直接安装已签名的 APK，独立运行，无需电脑、USB、ADB 或桌面客户端。

安卓签名证书 SHA-256：`{cert}`

**v0.3.4 更新亮点：**
- **新增英文界面并跟随系统语言（#73）：** 安卓独立版现已提供完整英文界面，默认跟随系统语言（中文系统显示简体中文，其他语言显示英文）；Android 13 及以上还可在系统「设置 → 应用 → Skyphone → 语言」中单独切换应用语言。
- **修复正式版无障碍重连误判导致会话中断（#74，关联 #71）：** 系统以缩写形式保存已启用的无障碍服务组件名，此前正式版（`com.skyphone.overlay`）匹配失败，导致无障碍服务短暂重连时被误判为权限撤销并立即中断会话；现在短暂重连会正常等待宽限期恢复，不再误断会话。

安卓端 v0.3.4 更新已通过单元测试与 CI，欢迎通过 Issues 与 Discussions 反馈真机体验。

**安卓和桌面 App 的 Fastest 模式**仅限 ChatGPT Pro Max 用户，用量最高可能约为默认速度的 10 倍。

按提示允许浏览器或文件管理器安装应用。请为手机控制开启 Skyphone 无障碍服务（部分系统需先在应用信息中允许受限制的设置）。默认语音流程无需悬浮窗权限。每次启动会话时需同意系统屏幕共享，语音需要麦克风权限，通知用于显示服务状态。屏幕内容会发送到服务端，查看敏感信息前请停止会话。

正式版（`com.skyphone.overlay`）与带 `.debug` 后缀的体验版可并存，数据和权限相互独立。请先停用体验版服务，再启用正式版服务。

## Desktop & CLI / 桌面版与命令行

{downloads}

> [!IMPORTANT]
> **Security fix & breaking change for `skyphone serve` callers (#72)**
>
> **English:** `skyphone serve` now requires `Authorization: Bearer <token>` on every route except `GET /healthz` (`/v1/sessions`, `/v1/notifications`, `/v1/tasks`, `/stop`), and returns `401 Unauthorized` without a valid token. If you call the local HTTP API directly, pass the token as follows:
> - **Set your own token (recommended):** start with `skyphone serve --token <your-secret>` or `SKYPHONE_SERVE_TOKEN=<your-secret> skyphone serve` (non-empty printable ASCII, no whitespace).
> - **Auto-generated token:** if you omit both, `skyphone serve` generates a new random one-time token on each startup and prints it to stdout (`skyphone serve API token for this run (send as 'Authorization: Bearer <token>'): <token>`); it is not saved to any file.
> - **Send it on every request:** add `-H "Authorization: Bearer <token>"`, e.g. `curl -H "Authorization: Bearer <token>" http://127.0.0.1:8787/v1/sessions`.
> - **Host / Origin checks:** every request (including `/healthz`) must use a `localhost` or IP-literal `Host` (loopback IPs only when bound to loopback), and any browser `Origin` must be `http(s)://localhost` or an allowed IP literal — domain names and `Origin: null` are rejected to block DNS rebinding and cross-site browser requests.
>
> **中文：** `skyphone serve` 本地 HTTP API 现在除 `GET /healthz` 外的所有接口（`/v1/sessions`、`/v1/notifications`、`/v1/tasks`、`/stop`）都必须携带 `Authorization: Bearer <token>` 请求头，否则返回 `401 Unauthorized`。如果你直接调用该 HTTP 接口，升级后请按以下方式获取并传递 token：
> - **自行指定 token（推荐）：** 启动时加上 `skyphone serve --token <你的密钥>`，或设置环境变量 `SKYPHONE_SERVE_TOKEN=<你的密钥> skyphone serve`（需为非空可见 ASCII 字符、不含空白）。
> - **自动生成一次性 token：** 若未指定，`skyphone serve` 每次启动都会生成随机 token 并打印到标准输出（`skyphone serve API token for this run (send as 'Authorization: Bearer <token>'): <token>`），不会写入任何文件。
> - **每次请求携带请求头：** 例如 `curl -H "Authorization: Bearer <token>" http://127.0.0.1:8787/v1/sessions`。
> - **Host / Origin 校验：** 所有请求（含 `/healthz`）的 `Host` 必须为 `localhost` 或 IP 字面量（绑定回环地址时仅允许回环 IP），浏览器请求的 `Origin`（如有）也须为 `http(s)://localhost` 或允许的 IP 字面量；域名与 `Origin: null` 会被拒绝，以防御 DNS 重绑定与跨站请求。

**What's new for Desktop & CLI in v0.3.4:**
- **Security: Bearer token & Host/Origin validation on `skyphone serve` (#72):** Protects the local HTTP API against unauthorized local processes, DNS rebinding and cross-site browser requests; see the upgrade notice above for how to pass the token.
- **Experimental Windows x64 USB iPhone preview & HID control (#33, thanks @tgeat):** Stream an iPhone screen over USB and send touch/keyboard HID input on Windows without a Mac or WebDriverAgent. This is **opt-in**: the published Windows desktop installers and CLI archives keep it disabled by default. To try it, build from source on Windows x64 (`--features ios` for the CLI, `--features windows-iphone-usb` for the desktop app) and set up the Python worker via `scripts/windows-ios/build.ps1` as documented in `docs/windows-iphone-usb.md` (requires Apple Mobile Device Service, an unlocked trusted iPhone in portrait with Developer Mode enabled).

**桌面版与命令行 v0.3.4 更新：**
- **安全修复：`skyphone serve` 新增 Bearer Token 鉴权与 Host/Origin 校验（#72）：** 防止本机未授权进程、DNS 重绑定与跨站网页请求调用本地 HTTP API；升级后的 token 获取与传递方式见上方提示。
- **实验性 Windows x64 USB 连接 iPhone 投屏与 HID 控制（#33，感谢 @tgeat）：** 在 Windows 上无需 Mac 或 WebDriverAgent，即可通过 USB 预览 iPhone 画面并进行触控/键盘 HID 控制。该功能为**可选开启（opt-in）**，本次发布的 Windows 桌面安装包与 CLI 压缩包默认均未开启；如需体验，请在 Windows x64 上从源码构建（CLI 加 `--features ios`，桌面端加 `--features windows-iphone-usb`），并按 `docs/windows-iphone-usb.md` 运行 `scripts/windows-ios/build.ps1` 配置 Python worker（需 Apple Mobile Device Service、已解锁并信任电脑的竖屏 iPhone 且开启开发者模式）。

**Desktop preview & control:** Discover devices and preview locally before ChatGPT sign-in (no account quota used); sign in with a paid ChatGPT account with Skydive access for voice or text control. Only computer-based Android control requires ADB.

**Unsigned desktop packages:** macOS `.dmg` / `.app.tar.gz` are ad-hoc signed and not notarized — on first launch, right-click the app and choose **Open** (or allow it in System Settings → Privacy & Security if Gatekeeper blocks it). Windows `.msi` / `-setup.exe` are not code-signed — choose **More info → Run anyway** if SmartScreen warns.

**桌面预览与控制：** 无需登录即可发现设备并本地预览画面（不消耗账号额度）；使用语音或文字控制需登录已开通 Skydive 的 ChatGPT 付费账号。仅通过电脑控制安卓时需要 ADB。

**未签名安装包说明：** macOS `.dmg` / `.app.tar.gz` 为本地 ad-hoc 签名、未公证，首次打开请右键点击应用选择「打开」（如被 Gatekeeper 拦截，可在「系统设置 → 隐私与安全性」中允许打开）。Windows `.msi` / `-setup.exe` 未做代码签名，如 SmartScreen 提示请选择「更多信息 → 仍要运行」。

### Verify downloads / 校验下载

Run `shasum -a 256 -c SHA256SUMS.txt` (macOS/Linux) or `Get-FileHash -Algorithm SHA256` against `SHA256SUMS.txt` (Windows).
下载后请运行 `shasum -a 256 -c SHA256SUMS.txt`（macOS/Linux）或在 Windows 上用 `Get-FileHash -Algorithm SHA256` 对照 `SHA256SUMS.txt` 校验。


Source / 源码 `{sha}`

Skyphone is distributed under the MIT License. Third-party components retain their respective terms. See `LICENSE` and `LICENSES/` in each package.

Skyphone 采用 MIT 许可证。第三方组件保留各自的许可条款，详见每个分发包内的 `LICENSE` 和 `LICENSES/`。


