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

**New in v0.3.6:**
- **Type commands during a live voice session (#87, refs #52):** Send typed instructions to Skydive without ending the current voice session — switch between voice and text anytime, even while the mic is muted or voice is paused. While a session is active, **Type a command** is always available on the Home screen, and you can also enable the optional **Text command** action under **Settings → Floating button and captions → Customize floating menu** (included in the **All** preset). Drafts stay in sync between both entry points, support multi-line text up to 2,000 characters, and sent commands are briefly echoed in captions (or a toast when captions are hidden).
- **Fix horizontal page turns on Xiaomi Home (#85, thanks @Shmily0826):** On Xiaomi Home (HyperOS / MIUI), a horizontal scroll could report success while the launcher stayed on the same page. Untargeted horizontal page-turn scrolls on Xiaomi Home now use a swipe that reliably turns the page in both directions.

Android updates in v0.3.6 have passed unit tests and CI; real-device feedback is welcome in Issues and Discussions.

**Fastest on Android and desktop** requires ChatGPT Pro Max and may use up to about 10 times as much of your usage allowance as the default speed.

Allow installation from your browser or file manager if prompted. Enable the Skyphone accessibility service for control (Android may require allowing restricted settings in App info first). The default voice flow does not need overlay permission. Approve screen sharing when starting each session, and allow microphone access for voice and notifications for service status. Screen content is shared with the service; stop the session before opening sensitive content.

The release app (`com.skyphone.overlay`) installs alongside the debug preview (`.debug`) with separate data and permissions. Disable the preview service before enabling the release service.

**安卓 11 及以上** · 在手机上直接安装已签名的 APK，独立运行，无需电脑、USB、ADB 或桌面客户端。

安卓签名证书 SHA-256：`{cert}`

**v0.3.6 更新亮点：**
- **语音会话中直接打字下达指令（#87，关联 #52）：** 无需结束当前语音会话，即可随时打字向 Skydive 下达指令，语音与文字随时切换，关麦或语音暂停时也能发送。会话进行中首页常驻「文字指令」入口，也可在「设置 → 悬浮钮与字幕 → 自定义悬浮菜单」中开启可选的「文字指令」项（「全部」预设已包含）。两处入口草稿实时同步，支持多行输入（最多 2000 字），发送后会在字幕区短暂回显（字幕隐藏时以提示条显示）。
- **修复小米桌面横向滑动不翻页（#85，感谢 @Shmily0826）：** 此前在小米桌面（HyperOS / MIUI）上横向滑动可能返回成功但桌面停留在原页；现在对小米桌面上未指定位置的横向翻页滑动改用可稳定双向翻页的手势。

安卓端 v0.3.6 更新已通过单元测试与 CI，欢迎通过 Issues 与 Discussions 反馈真机体验。

**安卓和桌面 App 的 Fastest 模式**仅限 ChatGPT Pro Max 用户，用量最高可能约为默认速度的 10 倍。

按提示允许浏览器或文件管理器安装应用。请为手机控制开启 Skyphone 无障碍服务（部分系统需先在应用信息中允许受限制的设置）。默认语音流程无需悬浮窗权限。每次启动会话时需同意系统屏幕共享，语音需要麦克风权限，通知用于显示服务状态。屏幕内容会发送到服务端，查看敏感信息前请停止会话。

正式版（`com.skyphone.overlay`）与带 `.debug` 后缀的体验版可并存，数据和权限相互独立。请先停用体验版服务，再启用正式版服务。

## Desktop & CLI / 桌面版与命令行

{downloads}

**What's new for Desktop & CLI in v0.3.6:**
- **Docs: English wording & punctuation fixes (#82, #83, #84, thanks @lunar-me):** Minor English wording and punctuation corrections in the README, iOS USB notes and release documentation.

**桌面版与命令行 v0.3.6 更新：**
- **文档：英文措辞与标点修正（#82、#83、#84，感谢 @lunar-me）：** 修正 README、iOS USB 说明与发版文档中的英文措辞与标点。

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


