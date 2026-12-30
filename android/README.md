# Skyphone Android

手机独立运行。麦克风与远端回复使用原生 WebRTC 音轨，服务端是否下发语音取决于会话能力。控制流程为
`MediaProjection` 本机采屏 → `org.webrtc` H.264 推流至 ChatGPT Skydive (`/realtime/sd`) → `skydive_v1` DataChannel 接收 `computer.*` 动作 → 通过无障碍服务或 Root 执行触控与输入 → 回传 `computer.command.results`。

## 构建要求

- 从当前源码构建的 APK 支持 Android 11（API 30）及以上，编译和目标版本仍为 API 36。已发布的 v0.3.2 APK 仍需 Android 13 及以上。
- JDK 21（例如 `export JAVA_HOME=/opt/homebrew/opt/openjdk@21`）
- Android SDK：`platform-tools`、`platforms;android-36`、`build-tools;36.0.0`
  （`export ANDROID_HOME=~/Library/Android/sdk`）
- Gradle Wrapper 8.11.1 + AGP 8.9.1 + Kotlin 2.0.21

```sh
cd android
./gradlew testDebugUnitTest assembleDebug
# 产物：app/build/outputs/apk/debug/app-debug.apk
```

## Android 11 和 12

- 通过系统的返回键或返回手势导航。通知开关由系统设置管理。录屏仍须每次授权，悬浮窗可选。
- 文字输入使用无障碍节点操作。部分输入框可能只支持替换整段文字，粘贴回退可能覆盖剪贴板。需要无障碍输入法连接的独立按键及撤销、重做快捷键可能不可用。
- 控制条占用独立的小悬浮窗，标注层保持不可触摸。可在首页或通知中结束共享。Android 11 的耳机路由由系统处理。
- 开启无障碍后，可在「设置 → 诊断与测试」中离线测试中文输入。普通模式无需 Root 或 LSPosed。

## 使用

- 界面支持简体中文和英文，默认跟随系统语言；非中文系统自动显示英文。Android 13 及以上也可在系统「设置 → 应用 → Skyphone → 语言」中单独切换。
- 首次打开请阅读语音与屏幕共享说明，连接账号，再按首页提示开启麦克风并选择操作方式。默认使用无障碍服务，已 Root 的手机也可以选择「使用 Root」。普通语音操作无需悬浮窗权限。设备已就绪时，从图标打开会请求系统屏幕共享，确认后等到「可以说话了」再开口。Android 每次会话都需要重新同意共享。
- 无需电脑即可直接登录：点击「使用 ChatGPT 登录」后，App 启动一个 5 分钟自动停止的 `specialUse` 前台服务在本机 `127.0.0.1:1455` 监听 `/auth/callback`，并用 Chrome Custom Tabs（不可用时回退系统浏览器）打开授权页。授权参数与桌面端 `src/auth.rs` 一致（`client_id=app_EMoamEEZ73f0CkXaXp7hrann`、`redirect_uri=http://localhost:1455/auth/callback`、`scope="openid profile email offline_access"`、PKCE S256）。浏览器回调经 `state` 校验后先关闭回环监听，再兑换令牌并返回 App，换取的 `access_token` 与 `chatgpt_account_id` 可直接用于 `/realtime/sd` 实时会话。
- 若 1455 端口被占用，或浏览器/VPN 无法自动回跳，可在账号页手动粘贴完整回调链接（或 `code=...&state=...` 参数）完成登录，解析规则与桌面 `skyphone login --manual` 一致。
- `access_token`、`refresh_token`、`id_token`、`account_id` 与过期时间使用 AndroidKeyStore AES-GCM 加密保存，不写入日志。会话启动或 Fastest 预检前若令牌临近过期（60 秒余量）会自动用 `refresh_token` 续期（遵循应用内 HTTP 代理设置）；遇到 401 或刷新令牌失效会提示重新登录，不静默重试。已有应用目录内有效 `auth.json` 会话继续兼容。「切换账号」使用 `prompt=select_account`，「退出登录」会结束当前会话并清除凭据与 Keystore 密钥。
- 说明：Android 登录复用 Codex 公开 OAuth 客户端（`app_EMoamEEZ73f0CkXaXp7hrann`），本项目与 OpenAI 无隶属关系；真实账号登录、回跳与实时会话仍需在真机上实测。详见[登录接入说明](app-links/README.md)。
- 语音和屏幕会发往所选服务。连续多轮复用同一连接，不转写麦克风输入。默认在说话期间本地暂停播放回复，服务端决定是否取消已有回复和动作。麦克风静音只关闭语音上行，屏幕和指令仍可用。
- 可选「设置 → 媒体共存」，默认关闭，下次会话生效。开启后，播放视频或音乐时可继续说指令；不为整个会话申请播放焦点，不强制通话路由，也不会因麦克风拾取媒体声而自动压低助手声音。回复使用系统助手语音通道，系统负责选择输出设备和音量，不修改其他应用的音量或播放状态。
- 共存模式检测到响铃、通话或其他应用的通信模式时会停止共享。系统关闭麦克风或录音失败仍会中断会话。不同系统、耳机和应用的混音、回声消除及录音策略可能不同，嘈杂环境可优先使用耳机。
- 首页、悬浮菜单或系统通知可以静音、恢复和停止。通知被禁用时，可用会话悬浮钮或回到首页停止。网络短暂中断时，应用会保留屏幕共享和静音状态，等待连接恢复。若连接持续中断，会在三分钟内自动重连，最多尝试六次。新连接可能丢失之前的对话上下文。点击停止可取消重连并结束共享。共享终止、无障碍服务被关闭或重连超时后，需要主动重试。
- 未开启媒体共存时，其他应用播放媒体占用音频焦点，麦克风上行和语音回复暂停，屏幕共享和任务继续。临时占用结束后语音会自动恢复。若播放器接管焦点，请在首页、悬浮菜单或通知中点「恢复语音」。原先手动静音的麦克风和已关闭的助手声音都会保持不变。检测到系统来电或通话模式时会停止共享。
- Android 16 允许提升通知时请求 [Live Updates](https://developer.android.com/develop/ui/views/notifications/live-update)，最终样式由系统决定。其余情况使用普通前台通知。[OPPO 流体云](https://open.oppomobile.com/documentation/page/info?id=12965) 另需泛在服务卡片项目、API 2.0、UPK/OML 模板及相应配置。本项目未接入该厂商服务。
- Default 使用 `sd-fast`。Fastest 使用 `sd-ultrafast`，仅支持 ChatGPT Pro Max，可能消耗最高约 10 倍额度。切换保存在 `skyphone_prefs.speed_tier`，下次会话使用新档位。
- 仅 Fastest 在启动前实时检查当前账号（若令牌临近过期会先自动续期，401 会提示重新登录）。旧版记忆档位和更换账号后需要先看提示。未确认资格时可重试或切回 Default，应用不会自行降档。升级后点「重新检查」。资格查询只访问 chatgpt.com，使用账号登录令牌和账号 ID，不发送麦克风或画面。
- 套餐判断依据为 OpenAI Codex 的 [usage 枚举](https://github.com/openai/codex/blob/main/codex-rs/codex-backend-openapi-models/src/models/rate_limit_status_payload.rs) 与 [账号清单结构](https://github.com/openai/codex/blob/main/codex-rs/backend-client/src/types.rs)。仅接受匹配账号的服务端 `plan_type=promax`。普通 `pro`、`prolite`、昵称和本地凭据中的套餐字段都不放行。接口缺少账号标识或套餐字段时再查账号清单，仍无法匹配则明确提示。资格交接仅在内存中保留 90 秒且只能用一次。最终模型可用性由服务端决定。
- 「设置 → 网络」仅提供可选 HTTP 代理，留空或清除后使用系统网络。「设置 → 诊断与测试」包含中文输入、防截屏和日志。会话不会自动保存画面，手动保存前请确认没有敏感内容。

## 悬浮钮与字幕

首次开始会话时，可点「去设置」并允许 Skyphone 显示在其他应用上层。点「暂不开启」仍可使用语音。之后可在「设置 → 悬浮钮与字幕」中管理权限，单独开关会话悬浮钮、文字回复和圈选高亮。共享整个屏幕时，悬浮钮和标注也会入画。Android 可能在安全页面隐藏悬浮窗。

- 轻点浮钮展开，拖动浮钮或收起区移动。首次进入「可以说话了」时开始计时，短暂重连期间继续计时。菜单默认 5 秒后收起，可改为 3 或 10 秒。可设置外形、颜色、大小和透明度。
- 「自定义悬浮菜单」可勾选和排序麦克风、助手声音、移动字幕、锁定穿透、显隐字幕和清除标注。时长和按键文字可隐藏。收起和停止始终保留；停止会结束语音和共享。
- 「关麦」静音本次会话的 WebRTC 语音上行，不关屏幕共享和助手声音，不修改系统麦克风开关。系统仍可能显示麦克风正在使用。「关声音」只静音助手，不影响麦克风、字幕及其他应用的声音。助手静音偏好跨会话保留。
- 两行字幕默认不接收触摸。选「移字幕」后，拖到目标位置松手保存，轻点或等待 12 秒取消。浮钮、字幕各自记忆横竖屏位置。选「展开时看全文」可在菜单中滚动阅读长回复。
- 选择「穿透」后，浮钮也不再响应触摸；这不会停止会话。请从首页或通知解锁。未共享时可用「预览悬浮钮与字幕」试用菜单与位置，无需录音或播放；只在点击「保存位置」后写入位置。
- 圈选和高亮仍跟随屏幕目标，悬浮窗外的点击会传给下方应用。可调整字号、停留时间和文字回复透明度（默认 0%，最高 70%）。透明度立即生效并自动保存，只影响文字和底色。自动模式下图形停留约 12 秒，文字按长度停留 12 至 45 秒。屏幕尺寸变化、锁屏或会话结束会清除标注。
- 手机连接时按标注窗口的可用性声明绘图和文字预览能力。仅开启控制条时不请求标注。会话进行中补授悬浮窗权限或开启文字回复、圈选高亮时，会自动平滑重连重协商，不中断采屏、Root/无障碍输入和首次就绪计时。流式文字按指令 ID 更新，只有最终指令返回执行结果。应用输入与屏幕回复分别处理。关闭控制条后，文字回复仍可显示在对应的屏幕位置。

电脑模式复用同一 APK 的绘制窗口。启动电脑端前请结束手机独立会话。CLI 和桌面端按顺序探测正式包、调试包中的标注服务，通过临时 ADB 转发连接。服务由系统 DUMP 权限保护，校验本地连接的调用方和本次会话标识。它仅接收绘图消息，USB 断开、连接超时或会话结束后关闭。普通控制可在未安装兼容服务或未授权时继续运行。

### 验证

1. 安装当前源码构建的 APK，在手机上开启悬浮窗权限，打开计算器的换算页。
2. 从仓库根目录运行下方命令，确认圆圈、文本和高亮框出现。点按被标记的入口，确认触摸能穿过标注层。
3. 停止会话，确认窗口消失，使用 `adb forward --list` 检查本次会话的转发已清理。
4. 关闭悬浮窗权限后重新启动，确认普通控制仍可使用。手机独立模式需已有有效账号及录屏授权。
5. 在预览里分别试精简、全部、取消所有可选项；检查窄屏换行、拖动、收起、显隐字幕、取消与保存位置。点按字幕下方，再锁定并点浮钮下方，确认下层计数增加。
6. 手机独立会话中分别操作麦克风和助手声音。核对首页、菜单和通知状态，手动关麦后重连不应开麦。锁定后从首页或通知解锁；停止后窗口与标注都应消失。

```sh
cargo run -- run --text "圈出温度图标，高亮长度一行，写一句解释，只标注，不点击" --max-duration 30
```

## 朗读回复（手机独立会话）

「设置 → 朗读回复」默认关闭。需要允许悬浮窗并开启「文字回复」。没有检测到云端语音时，使用 Android 语音引擎报告为已安装、无需联网的中文音色补读最终字幕。没有合适音色时仍可看字幕，不会自动下载音色。朗读走系统助手语音通道；听不清时请检查助手音量和输出设备。

- 只处理最终的 `computer.label`，不读取草稿、键盘输入、第三方应用界面文字或电脑模式的标注。连续修订以最后一条为准，单次最多朗读 300 个 UTF-16 单位，不改动原字幕。
- 等待约 650 毫秒再补读。最近两秒检测到云端语音则不补读；若远端稍后发声，立即停止本机朗读。按解码音频活动判断，特别迟到的云端语音仍可能和本机开头短暂重叠。
- 关闭朗读、接受下一条用户输入、清除对应字幕、重连或结束共享都会取消旧朗读。关闭朗读不影响云端语音和麦克风，也不修改系统音量。
- 验证：请求只显示一条文字回复；检查生成中的字幕不反复朗读，再测试清除、下一条输入、收到云端语音及关闭开关。无离线中文音色的设备应仍能显示字幕并执行命令。

## Root 模式

1. 在「设置 → Root 模式」点「验证并开启」，通过手机的 Root 管理器授予 Skyphone 权限。验证通过后，无需开启无障碍服务。切换操作方式前请先停止会话。
2. 在「设置 → 诊断与测试」中测试长按、滑动和双指缩放，输入框会接收手势并反馈结果。也可以测试点按并输入「你好，Skyphone」。这两项测试均无需登录或共享屏幕。中文等虚拟键盘无法键入的文字会替换系统剪贴板内容。
3. 启动语音控制时仍需登录 Skyphone、允许麦克风并确认系统共享。应用复用自己保存的登录状态，Root 模式不读取其他应用的凭据。

每次会话通过 `su` 启动一个输入进程，复用到会话结束。支持点击、长按、多点路径拖拽、滚动、快速滑动、双指缩放、系统导航和编辑快捷键。授权失败或输入进程断开时会中断会话，需检查授权或手动关闭 Root 模式。不同系统对输入注入的支持可能有差异，可先通过诊断页验证。

中文等无法直接键入的文字和含换行的文本会整段粘贴，避免聊天应用把换行当作发送键。特权进程写入剪贴板后核对本次写入的唯一标记。校验只读取剪贴板描述，不读取原有文字。写入被拒绝、无法核对标记或内容超过单次 256 KiB 的 UTF-8 传输上限时，本次输入会返回失败，不发送粘贴键。无需更改 Skyphone 普通应用进程的后台剪贴板权限。

### LSPosed 增强（可选）

Skyphone APK 内置现代 Xposed 模块（API 101+）。在 LSPosed 管理器中启用 Skyphone，保留推荐的「系统框架」静态作用域并重启手机。开启 Root 模式后，可在「设置 → LSPosed 增强」查看连接状态和使用说明。

模块在系统框架的虚拟显示创建过程中增强 Skyphone Root 会话的采屏能力。屏幕共享仍使用系统 MediaProjection 授权，点击和滑动复用 Root 输入。部分厂商的额外隐私屏蔽、硬件 DRM 和专用防注入机制仍可能有限制。

启用后原本受保护的画面可能进入系统屏幕共享并发送给 ChatGPT。如果已安装具有相同能力的模块，可以忽略 Skyphone 自带的 LSPosed 增强功能。

## 滚动与懒加载

试着说「往下翻，看到高德地图就停」或「向左浏览，回到上一张卡片」。普通滚动保留上下文，快速滑动仍使用单独的 `computer.fling`。55% 的上限约束手指在屏幕上的位移，应用自行决定列表移动的距离和分页吸附位置。

普通滚动的起点和终点都避开左右各 6%、上下各 8% 的系统手势区域。手机独立模式会从现有录屏流提取亮度样本，样本仅保存在内存中。电脑端默认使用距离限制和抬手减速。构建 CLI 时加上 `cargo build --features visual-scroll` 可为 H.264 会话启用本地解码和画面反馈。H.265 会话沿用基础滚动。

启用画面反馈后，每次手势结束会观察约 760 毫秒，画面稳定后可提前结束。新帧内容持续相同且原指令达到对应屏幕尺寸的 12% 时，最多重试一次，幅度不超过原指令的一半和屏幕的 22%。一直收不到新帧时直接暂停同向滚动。重试后仍无变化也会暂停，持续 4 秒，画面变化或反向滚动可提前解除。停止或新指令会打断等待。拖拽和快速滑动不会自动重放。

小米桌面（`com.miui.home`）有一项翻页适配。手机独立版使用无障碍服务、未检测到软键盘时，如果 `computer.scroll` 没有指定起点，横向距离达到屏宽的 12% 且至少为纵向距离的两倍，就会在 175 毫秒内划过屏宽的 59% 并立即抬手。画面无变化时不会追加短滑。要滚动桌面小组件，请指定起点。拖拽保持原有路径。

## 开发调试

手机独立运行时无需 ADB。电脑控制模式通过 ADB 连接同一台手机。

```sh
PKG=com.skyphone.overlay.debug
adb install app/build/outputs/apk/debug/app-debug.apk
adb shell pm grant $PKG android.permission.POST_NOTIFICATIONS
# 以下仅用于无障碍模式，Root 模式跳过
adb shell appops set $PKG ACCESS_RESTRICTED_SETTINGS allow
adb shell settings put secure enabled_accessibility_services \
  $PKG/com.skyphone.overlay.input.SkyAccessibilityService
adb shell settings put secure accessibility_enabled 1
```

普通用户手动开启步骤见 `../docs/android-overlay-feasibility.md`。

## 网络调试

- 实时连接固定访问 `https://chatgpt.com/realtime/sd`，禁用重定向。升级后清除旧的自定义目标，保留已设置的代理。只使用可信的 HTTP 代理，地址可写为 `host:port`，省略端口时沿用 7890。
- 网络：若手机无法直连 `chatgpt.com`，调试期可在 Mac 上执行
  `adb reverse tcp:7890 tcp:7890`，并在 App 的「HTTP 代理」中填入 `http://127.0.0.1:7890`。
  注意 HTTP 代理仅承载应用内 HTTPS 请求（TCP CONNECT），WebRTC 媒体（ICE/UDP）仍由手机直接连接远端候选地址。

## 目录结构

- `MainActivity.kt`：首页状态、权限引导、浏览器登录和录屏授权
- 界面文案：`res/values/strings.xml` 为默认英文，`res/values-zh/strings.xml` 为简体中文，两者的 key 与占位符必须一致（由 `StringResourcesTest` 校验）；`res/xml/locales_config.xml` 声明 `en` 与 `zh`，供 Android 13+ 系统「应用语言」设置使用
- `ui/Brand.kt`、`ui/Guide.kt`、`ui/SettingsPage.kt`：原生粒子标志、本地教学和设置
- 正式图标：`mipmap-anydpi-v26/ic_launcher.xml` 与 `ic_launcher_round.xml` 使用 `drawable/ic_launcher_background.xml`（全出血浅灰渐变，无白边）、`ic_launcher_foreground.xml`（蓝色双弧倾斜手机，位于 66dp 安全区内）与 `ic_launcher_monochrome.xml`（Android 13+ 主题单色）；`drawable/ic_splash_logo.xml` 用于深浅色启动画面，`drawable/mark.xml` 为 24dp 通知栏小图标
- `ui/SessionOverlay.kt` 管理手机独立模式的会话悬浮窗，包含计时、静音状态、停止按钮，以及控制条启用时的流式字幕。`marks/MarkWindow.kt` 负责屏幕图形标注，以及关闭控制条和电脑模式时的流式字幕与标注。
- `service/OverlayService.kt`：前台服务（`microphone` + `mediaProjection`）、会话生命周期、旋转监听、命令队列
- `service/SignInService.kt`：浏览器登录期间的短生命周期前台服务（`specialUse`，5 分钟超时自动停止），防止浏览器前台时系统冻结本机回环监听
- `net/ChatGptOAuth.kt`、`net/LoopbackServer.kt`、`net/SignIn.kt`、`net/TokenStore.kt`、`net/SessionRefresher.kt`、`net/AuthManager.kt`：Codex 公开客户端 PKCE 授权、`127.0.0.1:1455` 回环监听与 302 跳回、手动粘贴解析、AndroidKeyStore AES-GCM 加密存储、代理感知的令牌兑换与自动续期，以及既有 `auth.json` 兼容
- VoiceAudio.kt 负责音频焦点、耳机路由和释放，TurnMeter.kt 仅用 PCM 能量估计话末与插话，不缓存语音
- `capture/ProjectionCapturer.kt`：`MediaProjection` → `VirtualDisplay` → `SurfaceTextureHelper` → WebRTC `VideoFrame`，可手动导出采屏 PNG
- `capture/Geometry.kt`：16 像素对齐、长边 ≤1056 的编码尺寸计算与物理/编码坐标映射
- `webrtc/SkydiveRtcClient.kt`：SDP offer/answer 握手、H.264 `42e01f` 优先协商、`skydive_v1` DataChannel 协议与 RTC 统计
- `net/SkydiveApi.kt`：握手报文与速度档位（Default `sd-fast` / Fastest `sd-ultrafast`），首页可切换并持久化到 `SharedPreferences`
- `input/InputBackend.kt`、`input/SkyAccessibilityService.kt` & `input/CommandExecutor.kt`：点按、右键长按（600ms）、滑动/拖拽、`continueStroke`、多指 pinch 实验、Back/Home/Recents、`inputMethod.commitText` / `ACTION_SET_TEXT` 文字输入，以及无 IME 连接时的 `ACTION_IME_ENTER` 回退；未处理的按键如实回执 `failed` + `code`，展示指令只交给标注窗口处理，窗口不可用或不支持的绘制指令返回 `failed`，不触发触摸输入
- `service/SessionHealthGuard.kt`：区分无障碍短时重绑与真实撤权；短时解绑（设置仍开启）提供 3 秒宽限，宽限期内暂停实体动作、丢弃期间到达的批次并如实回执 `failed: accessibility_not_connected`（不积压重放），重连后复查会话、采屏与旋转有效性；真实撤权、超时、系统静音、用户停止或共享结束立即完整释放且不自动重启
- `input/RootInputConnection.kt` 负责授权、进程和管道，`input/RootInputBackend.kt` 将手势与按键转换为输入事件。待粘贴文字经私有管道传给 `input/RootClipboard.kt`，不进入命令行或日志。`input/RootInputMain.kt` 在特权进程内调用系统输入服务，Android 13 使用 [InputManager](https://android.googlesource.com/platform/frameworks/base/%2B/refs/heads/main/core/java/android/hardware/input/InputManager.java)，Android 14 及以上使用 [InputManagerGlobal](https://android.googlesource.com/platform/prebuilts/fullsdk/sources/%2B/refs/heads/androidx-datastore-release/android-34/android/hardware/input/InputManagerGlobal.java)。
- JVM 单测覆盖命令执行、Root 手势与通信、无障碍恢复、登录、会话重连和音视频协议。CI 运行 `./gradlew --no-daemon testDebugUnitTest testReleaseUnitTest lintDebug`。

## 语音验证

在获准使用的测试设备与账号上分别测 Default 和 Fastest。每档从图标启动，确认系统共享后进行三轮无敏感内容的操作，第二轮在回复中插话。检查外放回声、耳机插拔、来电中断、系统关闭麦克风、静音和停止。旋转、切换任务及从通知返回不应重新请求权限。停止后核对系统麦克风和共享指示，确认返回首页不会自动重连。

adb logcat -s SkyOverlay 中的 voice 时间均为单调时钟毫秒。readyMs 从 Activity 创建、新启动意图或点击开始至首个采集缓冲区和 session.created 均到达。permissionsMs 是系统授权和跳转设置耗时，netStartMs 是两者之差，包含本地准备。remoteDecodedMs 从 RTC 建联开始至首个有能量的远端 PCM 帧。turn 从 1 开始，warm 表示后续轮。actionMs 和 decodedMs 从最近一次本地能量超过门限至首次开始执行命令批次和首次远端非静音解码估算，要求至少 160 ms 静音确认话末。环境噪音、串音、重叠发言、过早返回和无语音下行都可能导致误差或缺样。解码时刻不等于扬声器出声时刻。
