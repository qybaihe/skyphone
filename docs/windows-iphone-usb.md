# Windows 上通过 USB 使用 iPhone

这是基于 Skyphone 0.3.0 的实验性本地改版。桌面端和启用 ios 功能的命令行端支持 Windows x64 连接 iPhone。使用前请关闭占用同一台手机的投屏程序。无需启动 Mirract、iUsbBridge、WebDriverAgent 或 Mac。

## 使用

1. 安装 Apple 的 Windows 移动设备驱动，确保 Apple Mobile Device Service 正在运行。用可传输数据的 USB 线连接，解锁手机，在手机上确认信任自己的电脑。
2. 保持手机竖屏。开启开发者模式并确保手机已挂载提供 Indigo HID 服务的开发者镜像。连接采用 iOS 17.4 起的 USB CoreDeviceProxy，能否使用取决于系统和开发者镜像。此实现只在一台真机上验证过。
3. 打开本地改版的 `skyphone-app.exe`。单台设备默认自动进入本地预览。多台设备可在右上角选择 iPhone，再开始预览。第一次连接需要数秒。
4. 在本地预览区开启「鼠标控制」，点击画面或按下鼠标左键拖动后松开。再次点开关即可关闭。关闭预览或切换手机后要重新开启。
5. 要使用 AI，先在 Skyphone 内登录 ChatGPT，再点「开始会话」。这会把手机画面发给 Skydive，请先隐藏通知、验证码和敏感信息。鼠标控制只在本地预览时可用。先用计算器里的无敏感任务试验。
6. 点停止或断开设备。窗口关闭可能会最小化到托盘，完全停止请从托盘退出 Skyphone。

## 连接问题

- 列表为空时先检查数据线和 Apple Mobile Device Service。设备列表来自本机 Apple USB 服务。能列出设备只代表枚举成功。
- 连接失败时检查手机是否解锁、已信任电脑、开发者模式和开发者镜像是否可用。重启手机后可能需要重新挂载镜像。此程序不代为更改信任或开发者模式，不捆绑 Apple 驱动和镜像。镜像工具说明请参阅 [pymobiledevice3 故障排查](https://github.com/doronz88/pymobiledevice3/blob/master/docs/guides/troubleshooting.md)。
- 保留程序旁的 runtime 目录及 DLL。两个客户端请勿同时使用一台设备。原版 Skyphone 的 Windows 安装包不包含这些改动。
- 屏幕方向或尺寸改变时，请转回竖屏后断开重连。USB 键盘目前只实现美式 ASCII 输入。手势、文本、App 启动及实时视频服务的可用性随 iOS 版本和镜像变化。没有实现剪贴板同步、手机麦克风或多点手动控制。
- 本地预览无需账号。远程服务还受账号、网络和服务可用性影响。现有 HTTP 服务和 MCP 接口仍以 Android 为主。

## 本地验证

在程序目录里执行以下命令，只做枚举和本地编码。输出包含设备序列号，请在分享前隐去。

```powershell
.\skyphone.exe devices --platform ios
.\skyphone.exe run --ios --dry-run --dry-run-secs 5
```

## 编译

在已有 Windows Rust、C/C++ 工具链、CMake、Node、npm 和 Python 3.12 x64 的环境中，从仓库根目录运行。第二行示例使用 Python Launcher 定位解释器。

```powershell
$pythonPath = py -3.12 -c "import sys; print(sys.executable)"
.\scripts\windows-ios\build.ps1 -Python $pythonPath
```

构建脚本会在 target/windows-ios 中准备一个本地虚拟环境。这个虚拟环境使用本机的基础 Python，移动到另一台电脑后需要在目标机上重新构建。已打包的本机便携目录含独立的 Python 解释器。开发时也可将 SKYPHONE_IOS_PYTHON 指向安装了 scripts/windows-ios/requirements.txt 依赖的 python.exe 绝对路径。

```powershell
cargo test --locked --features ios --lib ios::
cargo test --locked --features ios --test ios_simulator ios_mock_wda_skydive_webrtc_loopback_executes_commands_and_streams_h264
cargo test --locked --manifest-path app/src-tauri/Cargo.toml --lib
.\target\windows-ios\runtime\Scripts\python.exe -B tests/test_windows_usb.py
```

## 结构与许可

Rust 使用 Apple Mobile Device Service 的 usbmux ListDevices 枚举 USB 设备。每个会话启动一个独立的 Python 子进程，通过标准输入发送 JSON 控制命令，标准输出采用带类型标签的全双工二进制协议异步推送视频帧与命令响应，使触控/键盘操作与实时画面并行不互相阻塞。子进程只选择指定序列号的有线设备，借助 pymobiledevice3 建立用户态隧道。支持实时视频的 iOS 27 设备优先使用 CoreDevice 的 HEVC RTP 视频流，并经自定义多线程 PyAV（FFmpeg `SLICE` 解码 + C 层裁剪缩放 + MJPEG 编码）直接输出对齐尺寸的预览帧，不启动 VNC 或 HTTP 服务；实时视频不可用时回退到 DVT 截图。升级依赖时需要重新测试私有流控制接口和真机手势。

本地预览阶段采用零重编码 JPEG 透传并按需延迟启动 OpenH264，可原生支持最高 60 fps 预览；点击「开始会话」升级至 Skydive 后再在独立异步任务中启动 OpenH264 编码并推送至 WebRTC，不阻塞本地画面。鼠标与 Skydive 共享同一套触控映射，从画面坐标换算为设备像素，再归一化为 Indigo HID 触点。窗口坐标计算排除预览留白。启动或停止预览不会自动向手机发送测试手势。

Skyphone 上游使用 MIT 许可。本机使用的 [pymobiledevice3 11.82.0](https://pypi.org/project/pymobiledevice3/11.82.0/) 和 [pmd-pytcp 0.3.9](https://pypi.org/project/pmd-pytcp/0.3.9/) 均标为 GPL-3.0-or-later。Python、PyAV、FFmpeg 库、Pillow、WebView2 等组件各有许可。此目录供本机验证。对外分发前需核对相关许可、版权声明和对应源码提供要求。
