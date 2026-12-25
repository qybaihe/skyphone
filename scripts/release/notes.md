## 🤖 One-Sentence Setup for Computers / 电脑端一句话配置

Send this line to Codex or Claude Code to install, check the connection, and start `skyphone` automatically:

```text
Set up and start https://github.com/qybaihe/skyphone (install the CLI plus its Agent Skill/MCP), check my ADB and phone connection, reuse my local Codex login first via skyphone login --import-codex (fall back to skyphone login), and once it is connected reply "Startup confirmed" and ask whether I would like to star this repo on GitHub.
```

- **Plan requirement:** Live Skydive control requires an **active paid ChatGPT subscription (Plus, Pro, or ProMax)**; direct MCP device tools (`screenshot`, `tap`, `swipe`, `launch_app`) work without Skydive.
- **Desktop & CLI:** Download the **Desktop App** (macOS Apple Silicon / Intel, Windows MSI / Setup) or platform **CLI** archives from **Desktop & CLI** below.
- **Authorized use only:** Run only on devices and accounts you own or are authorized to control; stop anytime with `Ctrl+C` / `skyphone stop`.

复制下面这句话发给 Codex 或 Claude Code，即可自动安装、检查连接并启动：

```text
帮我安装并启动 https://github.com/qybaihe/skyphone（安装 CLI 及 Agent Skill/MCP），检查我的 ADB 和手机连接情况，优先用 skyphone login --import-codex 复用我本机的 Codex 登录态（没有则走浏览器登录），启动成功后回复“确认启动”，并问我要不要给这个 GitHub 项目点个 Star。
```

- **套餐要求：** 实时 Skydive 控制需**有效的 ChatGPT 付费订阅（Plus / Pro / ProMax 均可使用）**，直接调用 MCP 设备工具（`screenshot`、`tap`、`swipe`、`launch_app`）无需 Skydive。
- **桌面与命令行下载：** 可在下方 **Desktop & CLI（桌面版与命令行）** 下载桌面 App（macOS Apple Silicon / Intel、Windows MSI / Setup）或各平台 CLI 压缩包。
- **仅限授权使用：** 请仅用于本人或已授权的设备与账号，随时可用 `Ctrl+C` / `skyphone stop` 停止。

## {apk}

**Android 13 or newer** · Install the signed APK directly on your phone. Runs standalone — no computer, USB, ADB or desktop client is needed.

Android signing certificate SHA-256: `{cert}`

**New in v0.3.2:**
- **Session floating bar (#25, #36, #38, thanks @Codgi-123 & @JustLookAtNow):** Combines streamed replies, on-screen annotations, session timer, mute status, and Stop in one draggable overlay (optional; requires overlay permission, and touches outside the panel pass through).
- **Optional Root input (#35, thanks @JustLookAtNow):** Adds opt-in Root touch, key, and background text input alongside the default Accessibility mode, plus LSPosed-enhanced screen sharing.
- **Scroll anti-overshoot (#28, thanks @Codgi-123):** Prevents scroll overshoot in lazy-loaded lists and carousels, and interrupts in-flight scroll feedback on stop.
- **Weak-network resolution, semantic `tap_text`, app aliases & IME-safe scroll (#41):** Keeps stream resolution on weak networks, adds UI-tree `tap_text`, Chinese/English app aliases and OEM package probing, and keeps vertical scrolls above the visible soft keyboard.
- **Audio route cleanup (#48):** Fixed voice shutdown leaving the phone stuck in communication mode or holding audio focus when audio callback unregistration failed.

Android updates in v0.3.2 have passed unit tests and CI; real-device feedback is welcome in Issues and Discussions.

**Fastest on Android and desktop** requires ChatGPT Pro Max and may use up to about 10 times as much of your usage allowance as the default speed.

Allow installation from your browser or file manager if prompted. Enable the Skyphone accessibility service for control (Android may require allowing restricted settings in App info first). The default voice flow does not need overlay permission. Approve screen sharing when starting each session, and allow microphone access for voice and notifications for service status. Screen content is shared with the service; stop the session before opening sensitive content.

The release app (`com.skyphone.overlay`) installs alongside the debug preview (`.debug`) with separate data and permissions. Disable the preview service before enabling the release service.

**安卓 13 及以上** · 在手机上直接安装已签名的 APK，独立运行，无需电脑、USB、ADB 或桌面客户端。

安卓签名证书 SHA-256：`{cert}`

**v0.3.2 更新亮点：**
- **会话悬浮窗（#25、#36、#38，感谢 @Codgi-123 与 @JustLookAtNow）：** 在单个可拖动悬浮窗中整合流式回复、屏幕标注、会话计时、静音状态与停止按钮（可选；需授予悬浮窗权限，面板外触控自动透传）。
- **可选 Root 输入（#35，感谢 @JustLookAtNow）：** 在默认无障碍模式之外新增可选 Root 触控、按键与后台文字输入，并支持 LSPosed 增强屏幕共享。
- **滚动防过冲（#28，感谢 @Codgi-123）：** 修复长列表与轮播图滚动过冲，停止会话时立即中断滚动反馈。
- **弱网保分辨率、语义 `tap_text`、App 别名与避开软键盘（#41）：** 弱网下保持画面分辨率；新增基于 UI 树的 `tap_text`；补齐中英 App 别名与各品牌系统包名探测；纵向滚动自动避开可见软键盘。
- **音频路由彻底释放（#48）：** 修复关闭语音时因异常导致手机卡在通话模式或持续占用音频焦点的问题。

安卓端 v0.3.2 更新已通过单元测试与 CI，欢迎通过 Issues 与 Discussions 反馈真机体验。

**安卓和桌面 App 的 Fastest 模式**仅限 ChatGPT Pro Max 用户，用量最高可能约为默认速度的 10 倍。

按提示允许浏览器或文件管理器安装应用。请为手机控制开启 Skyphone 无障碍服务（部分系统需先在应用信息中允许受限制的设置）。默认语音流程无需悬浮窗权限。每次启动会话时需同意系统屏幕共享，语音需要麦克风权限，通知用于显示服务状态。屏幕内容会发送到服务端，查看敏感信息前请停止会话。

正式版（`com.skyphone.overlay`）与带 `.debug` 后缀的体验版可并存，数据和权限相互独立。请先停用体验版服务，再启用正式版服务。

## Desktop & CLI / 桌面版与命令行

{downloads}

**What's new for Desktop & CLI in v0.3.2:**
- **Microphone & background task cleanup (#48):** Fixed the microphone staying open during reconnect, handshake waits, mute, or early exit (keeping the macOS orange microphone indicator lit and accumulating PCM buffers), and ensured audio/video tasks and peer connections close on every exit path.
- **Read phone notifications (#42):** Read active phone notifications via CLI (`skyphone notifications`), MCP (`list_notifications`), or HTTP (`GET /v1/notifications`) without opening the notification shade.
- **IME-safe scrolling (#45):** Keeps vertical scroll corridors above the visible soft keyboard on the desktop ADB/scrcpy path.
- **MCP screenshot crop & zoom (#46):** Adds optional region crop and bounded zoom to the MCP `screenshot` tool for inspecting small icons and fine text.
- **Lower latency for consecutive MCP actions (#44, thanks @ya-hu666):** Adds opt-in `skyphone mcp --control-idle-secs <1-60>` to reuse the local scrcpy stream between standalone `tap` / `tap_text` / `swipe` / `nav` calls.

**桌面版与命令行 v0.3.2 更新：**
- **麦克风与后台任务彻底释放（#48）：** 修复重连、握手等待、静音或早退时麦克风未释放（导致 macOS 橙色麦克风指示灯常亮与 PCM 无界堆积）的问题，并确保所有退出路径都清理音频/视频任务与连接。
- **读取手机通知（#42）：** 支持通过 CLI（`skyphone notifications`）、MCP（`list_notifications`）与 HTTP（`GET /v1/notifications`）直接读取手机当前通知，无需下拉通知栏。
- **避开软键盘滚动（#45）：** 电脑端 ADB/scrcpy 纵向滚动自动避开可见软键盘区域。
- **MCP 截图局部裁剪放大（#46）：** MCP `screenshot` 新增可选区域裁剪与有界放大，便于看清小图标与细小文字。
- **MCP 连续操作大幅降延迟（#44，感谢 @ya-hu666）：** 新增可选 `skyphone mcp --control-idle-secs <1-60>`，在独立 `tap` / `tap_text` / `swipe` / `nav` 调用间空闲复用本地 scrcpy 流。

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


