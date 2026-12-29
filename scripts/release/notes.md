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

> [!IMPORTANT]
> **Security hardening in v0.3.5 — all users are encouraged to upgrade (#80)**
>
> **English:** This release strengthens input validation for Android app package names and sign-in callbacks across the desktop app, CLI and standalone Android app. **All users are encouraged to upgrade to v0.3.5.**
>
> **中文：** 本次更新加强了电脑端、命令行与安卓独立版对应用包名与登录回调的输入校验。**建议所有用户升级至 v0.3.5。**

## {apk}

**Android 11 or newer** · Install the signed APK directly on your phone. Runs standalone — no computer, USB, ADB or desktop client is needed.

Android signing certificate SHA-256: `{cert}`

**New in v0.3.5:**
- **Security hardening for sign-in callbacks (#80):** Strengthened input validation for login callbacks in the standalone Android app; requests that do not match the pending sign-in are ignored instead of interrupting it. All users are encouraged to upgrade.
- **Fix annotation commands failing after disabling screen annotations mid-session (#76, refs #71):** Turning off every option under **Settings → Screen annotations** during a session previously caused subsequent annotation commands from the model to keep failing. Drawing capability is now renegotiated whenever annotations are toggled mid-session, so sessions continue smoothly.

Android updates in v0.3.5 have passed unit tests and CI; real-device feedback is welcome in Issues and Discussions.

**Fastest on Android and desktop** requires ChatGPT Pro Max and may use up to about 10 times as much of your usage allowance as the default speed.

Allow installation from your browser or file manager if prompted. Enable the Skyphone accessibility service for control (Android may require allowing restricted settings in App info first). The default voice flow does not need overlay permission. Approve screen sharing when starting each session, and allow microphone access for voice and notifications for service status. Screen content is shared with the service; stop the session before opening sensitive content.

The release app (`com.skyphone.overlay`) installs alongside the debug preview (`.debug`) with separate data and permissions. Disable the preview service before enabling the release service.

**安卓 11 及以上** · 在手机上直接安装已签名的 APK，独立运行，无需电脑、USB、ADB 或桌面客户端。

安卓签名证书 SHA-256：`{cert}`

**v0.3.5 更新亮点：**
- **安全加固：加强登录回调输入校验（#80）：** 安卓独立版加强了登录回调的输入校验，与当前登录不匹配的请求会被忽略，不再打断正在进行的登录；建议所有用户升级。
- **修复会话中途关闭全部屏幕标注后模型标注持续失败（#76，关联 #71）：** 此前在会话进行中关闭「设置 → 屏幕标注」下的全部选项后，模型后续的标注指令会持续失败；现在会话中途切换屏幕标注时会重新协商绘制能力，会话可顺畅继续。

安卓端 v0.3.5 更新已通过单元测试与 CI，欢迎通过 Issues 与 Discussions 反馈真机体验。

**安卓和桌面 App 的 Fastest 模式**仅限 ChatGPT Pro Max 用户，用量最高可能约为默认速度的 10 倍。

按提示允许浏览器或文件管理器安装应用。请为手机控制开启 Skyphone 无障碍服务（部分系统需先在应用信息中允许受限制的设置）。默认语音流程无需悬浮窗权限。每次启动会话时需同意系统屏幕共享，语音需要麦克风权限，通知用于显示服务状态。屏幕内容会发送到服务端，查看敏感信息前请停止会话。

正式版（`com.skyphone.overlay`）与带 `.debug` 后缀的体验版可并存，数据和权限相互独立。请先停用体验版服务，再启用正式版服务。

## Desktop & CLI / 桌面版与命令行

{downloads}

**What's new for Desktop & CLI in v0.3.5:**
- **Security hardening for app package names & sign-in callbacks (#80):** App launches now strictly validate Android package names before running, and desktop/CLI sign-in callbacks ignore requests that do not match the pending sign-in. **All users are encouraged to upgrade to v0.3.5.**
- **Docs: punctuation & wording fixes (#78, #79, thanks @lunar-me):** Minor punctuation and wording corrections in the release and distribution notices documentation.

**桌面版与命令行 v0.3.5 更新：**
- **安全加固：加强应用包名与登录回调输入校验（#80）：** 启动应用前会严格校验 Android 包名格式，电脑端与命令行登录回调会忽略与当前登录不匹配的请求。**建议所有用户升级至 v0.3.5。**
- **文档：标点与措辞修正（#78、#79，感谢 @lunar-me）：** 修正发版清单与分发声明文档中的标点与措辞。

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


