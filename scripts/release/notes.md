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

**New in v0.3.3:**
- **Android 11 & 12 support (#61, closes #60, thanks @zgx949):** The standalone APK now installs and runs on Android 11 (API 30) and 12, no longer limited to Android 13+; newer APIs are guarded, API 30–32 use accessibility node actions for text input, and `targetSdk` stays 36.
- **Configurable session floating button (#66, thanks @BinTaoMa):** Customize the session floating button and control the microphone and assistant sound independently, with reorderable or hideable actions and a lock mode for full touch-through.
- **Keep sessions during media playback & optional Media coexistence (#64, #67, closes #58, thanks @TFboy1 & @BinTaoMa):** When media playback takes audio focus, the session and screen sharing stay alive and voice can resume anytime; opt-in **Settings → Media coexistence** lets you give voice commands while a video keeps playing.
- **Offline Chinese readout for text-only replies (#68, thanks @BinTaoMa):** When the cloud returns only text, opt-in **Settings → Read replies aloud** speaks final captions with an installed offline Chinese voice on the phone.
- **Touch pass-through fixes for marks & overlay (#65, #69, closes #53, thanks @GWDx):** Fixed the whole screen becoming untouchable after enabling screen annotations or the overlay; touches outside session controls pass through reliably.
- **Text input keeps existing content (#59, thanks @GWDx):** Fixed standalone text input overwriting text already present in the input field.

Android updates in v0.3.3 have passed unit tests and CI; real-device feedback is welcome in Issues and Discussions.

**Fastest on Android and desktop** requires ChatGPT Pro Max and may use up to about 10 times as much of your usage allowance as the default speed.

Allow installation from your browser or file manager if prompted. Enable the Skyphone accessibility service for control (Android may require allowing restricted settings in App info first). The default voice flow does not need overlay permission. Approve screen sharing when starting each session, and allow microphone access for voice and notifications for service status. Screen content is shared with the service; stop the session before opening sensitive content.

The release app (`com.skyphone.overlay`) installs alongside the debug preview (`.debug`) with separate data and permissions. Disable the preview service before enabling the release service.

**安卓 11 及以上** · 在手机上直接安装已签名的 APK，独立运行，无需电脑、USB、ADB 或桌面客户端。

安卓签名证书 SHA-256：`{cert}`

**v0.3.3 更新亮点：**
- **支持 Android 11 和 12（#61，关闭 #60，感谢 @zgx949）：** 独立版 APK 现可在 Android 11（API 30）和 12 上安装使用，不再仅限 Android 13+；对高版本 API 做了兼容保护，API 30–32 使用无障碍节点操作输入文字，`targetSdk` 仍为 36。
- **自定义会话悬浮钮（#66，感谢 @BinTaoMa）：** 可自定义会话悬浮钮，分开控制麦克风与助手声音，支持调整顺序或隐藏操作项，锁定后完全透传触控。
- **媒体播放不中断会话与可选「媒体共存」（#64、#67，关闭 #58，感谢 @TFboy1 与 @BinTaoMa）：** 播放媒体占用音频焦点时保留会话与屏幕共享，可随时恢复语音；另可在「设置 → 媒体共存」中开启可选共存模式，边播视频边说指令。
- **离线中文音色朗读纯文字回复（#68，感谢 @BinTaoMa）：** 云端只回文字时，可在「设置 → 朗读回复」中开启用手机本地已安装的离线中文音色朗读最终字幕。
- **修复屏幕标记与悬浮层遮挡触控（#65、#69，关闭 #53，感谢 @GWDx）：** 修复开启屏幕标记或悬浮层后整块屏幕无法触摸的问题，控制区以外的触控可正常透传。
- **修复输入文字覆盖原有内容（#59，感谢 @GWDx）：** 修复独立版输入文字时覆盖输入框原有内容的问题。

安卓端 v0.3.3 更新已通过单元测试与 CI，欢迎通过 Issues 与 Discussions 反馈真机体验。

**安卓和桌面 App 的 Fastest 模式**仅限 ChatGPT Pro Max 用户，用量最高可能约为默认速度的 10 倍。

按提示允许浏览器或文件管理器安装应用。请为手机控制开启 Skyphone 无障碍服务（部分系统需先在应用信息中允许受限制的设置）。默认语音流程无需悬浮窗权限。每次启动会话时需同意系统屏幕共享，语音需要麦克风权限，通知用于显示服务状态。屏幕内容会发送到服务端，查看敏感信息前请停止会话。

正式版（`com.skyphone.overlay`）与带 `.debug` 后缀的体验版可并存，数据和权限相互独立。请先停用体验版服务，再启用正式版服务。

## Desktop & CLI / 桌面版与命令行

{downloads}

**What's new for Desktop & CLI in v0.3.3:**
- **Keep sessions awake & leave the screen on (#63, thanks @BoYanZh):** Adds `--keep-active` and `--leave-screen-on` to `skyphone run` / `skyphone up`, so idle wireless sessions do not hit the screen timeout and exiting does not force the phone back to sleep.
- **Choose the hardware video encoder (#55, closes #54, thanks @Echolonius):** Adds `--video-encoder` and `SCRCPY_VIDEO_ENCODER` to pin a specific hardware encoder, avoiding crashes from broken default encoders (such as on Android 9 devices).
- **Accurate `skyphone serve` session lifecycle (#51, closes #47):** Finished sessions are recorded and evicted instead of showing as running forever, and `wait_ms` timeouts return a distinct `504` with `timed_out: true`.
- **Recognize ChatGPT Pro Lite (#62, thanks @BoYanZh):** CLI plan checks and `skyphone doctor` now recognize ChatGPT Pro Lite as a paid plan.
- **Stabilized `doctor` & CI tests (#50):** Fixed intermittent false "no device" reports in `skyphone doctor` and flaky Ubuntu CI tests.
- **Docs: endpoint, credential & risk notes (#56, closes #20, thanks @Echolonius):** Clarified the Skydive endpoint, local credential copies, and device-control risks in the documentation.

**桌面版与命令行 v0.3.3 更新：**
- **保持会话唤醒与退出不熄屏（#63，感谢 @BoYanZh）：** `skyphone run` / `skyphone up` 新增 `--keep-active` 与 `--leave-screen-on`，避免无线空闲会话触发系统息屏超时，退出时也不强制手机重新息屏。
- **指定硬编编码器（#55，关闭 #54，感谢 @Echolonius）：** 新增 `--video-encoder` 与 `SCRCPY_VIDEO_ENCODER` 指定硬编编码器，规避部分设备（如 Android 9）默认编码器崩溃导致的画面中断。
- **修复 `skyphone serve` 会话状态（#51，关闭 #47）：** 已结束会话会正确记录并清理，不再永远显示运行中；`wait_ms` 超时返回明确的 `504` 与 `timed_out: true`，便于区分。
- **识别 ChatGPT Pro Lite 套餐（#62，感谢 @BoYanZh）：** CLI 套餐检查与 `skyphone doctor` 现已识别 ChatGPT Pro Lite 付费套餐。
- **修复 `doctor` 误报与 CI 偶发失败（#50）：** 修复 `skyphone doctor` 偶发误报无设备的问题，并稳定 Ubuntu CI 偶发失败的测试。
- **文档：接口、凭据与风险说明（#56，关闭 #20，感谢 @Echolonius）：** 补充 Skydive 接口、本机凭据副本与设备控制风险的说明。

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


