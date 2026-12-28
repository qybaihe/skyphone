---
name: skyphone
description: Control an Android phone or emulator in real time with voice, text, or MCP tools. Use when the user wants to connect to or operate an Android phone/emulator (e.g. "连上我的手机", "帮我打开设置", "open Settings/WeChat on my phone", "tap, swipe, or launch an app"), read active phone notifications (WeChat messages, SMS verification codes, delivery status), automate mobile UI testing or app QA, inspect device screens, or start a hands-free voice control session via skyphone.
---

# skyphone

`skyphone` bridges Android phones and emulators (via `adb` + zero-transcode `scrcpy` H.264/H.265) to ChatGPT Skydive over WebRTC, and also exposes direct MCP phone-control tools. If ADB can mirror the screen, `skyphone` can operate it.

## When to use

- The user asks to connect to their phone/emulator and do something ("连上我的手机帮我打开设置", "open camera on my Android", "check battery usage on my phone").
- Mobile UI automation, exploratory QA, or end-to-end app testing on a real device or emulator.
- Hands-free voice control (`--voice`) or continuous background phone assistance (`--daemon`).
- Direct programmatic phone control from an agent via MCP tools (`skyphone mcp`).

## One-command workflow for agents

1. **Diagnose first (read-only):**
   ```sh
   skyphone doctor --json
   ```
   - Parse the JSON `checks[]` array. Each item has `id`, `status` (`ok` | `warn` | `fail`), `message`, optional `detail`, and an optional **`fix`** field containing a directly executable command.
   - Execute `fix` commands for `fail` items yourself when non-interactive:
     - Inside Codex (or whenever `~/.codex/auth.json` exists), prefer `skyphone login --import-codex`.
     - On a remote/SSH host without a browser, use `skyphone login --manual` and ask the user to paste the redirect URL.
     - Prefetch the scrcpy server jar with `skyphone doctor --prefetch`.
     - Clean up leftover processes/forwards with `skyphone doctor --fix`.
   - Exit code is `0` when there are no `fail` items (`warn` is non-blocking), and `1` when any check `fail`s.

2. **Run a bounded single task (recommended for automation / QA):**
   ```sh
   skyphone run --text "Open Settings and check battery usage" --once --max-duration 60
   ```
   Or let `skyphone up` handle login import, adb startup, emulator auto-connect, scrcpy prefetch, and residue cleanup first:
   ```sh
   skyphone up --text "Open Settings and check battery usage" --once --max-duration 60
   ```

3. **Run a persistent background session (continuous voice or text):**
   ```sh
   skyphone up --voice --daemon
   # speak directly into the Android phone's microphone (Android 11+):
   skyphone up --voice --mic phone --daemon
   # or text-driven without a microphone:
   skyphone up --text "Stay on the home screen and follow my instructions" --daemon
   ```
   - Choose the voice microphone with `--mic computer|phone` (default `computer`; also on `run`, `serve`, `mcp`):
     - `--mic computer` uses the local computer microphone (`cpal`) and can be combined with `--phone-audio` to mix in device playback.
     - `--mic phone` captures the Android device microphone via scrcpy (`audio=true audio_source=mic`, automatically falling back to `mic-voice-communication` then `mic-voice-recognition` if a source is unavailable) and streams it as WebRTC voice without opening the computer mic. Requires Android 11+; mutually exclusive with `--phone-audio`; not supported on `--ios` (use `--mic computer`).
   - Inspect running sessions and recent logs: `skyphone status [--json] [--device <serial>]`
   - Stop a session: `skyphone stop --device <serial>` or `skyphone stop --all`
   - Daemon state lives in `~/.skyphone/run/<serial>.pid` and `~/.skyphone/run/<serial>.log`.

4. **Or use direct MCP tools (after `skyphone mcp install --agent codex|claude|cursor`):**
   - `list_devices` -> `screenshot` -> `tap_text` / `tap` / `swipe` / `launch_app` / `nav`
   - `screenshot` optional crop/zoom for small icons, buttons, or fine text: pass `x`, `y`, `width`, `height` (screenshot pixels) or `center_x`, `center_y` with optional `size` (`small`=1/6, `medium`=1/3 [default], `large`=1/2 of the screen). Regions are clamped to the screen (minimum 16x16 px) and upscaled up to 3x; the text result reports `crop origin=(x0,y0)` and `scale`, so convert local points back with `original_x = x0 + local_x / scale`, `original_y = y0 + local_y / scale` (and scale to the stream size from `list_devices`) before calling `tap` — never pass local cropped coordinates directly to `tap`.
   - `list_notifications` (`serial`, optional `include_ongoing` [default `true`], optional `package` alias/name) — read active phone notifications (messages, verification codes, delivery updates).
   - `start_session` -> `send_instruction` -> `stop_session` for model-driven control (`start_session` accepts `"voice": true` and `"mic": "computer" | "phone"`; invalid `mic` values are rejected).

5. **Latency tuning (`--speed` / `--model`):**
   - Default speed is `--speed default` (`session.model = "sd-fast"`), which balances responsiveness and quota usage.
   - For latency-sensitive interactive or voice control, use `--speed ultrafast` (`session.model = "sd-ultrafast"`):
     ```sh
     skyphone up --voice --speed ultrafast --daemon
     # or MCP: start_session {"serial": "...", "speed": "ultrafast"}
     ```
   - **Quota warning:** OpenAI notes `ultrafast` can consume **up to 10x more quota** than the default tier; use it when low latency matters, and switch back to `--speed default` for long-running or batch QA tasks.
   - To target a specific Skydive model directly, pass `--model <slug>` (or `"model": "<slug>"` in MCP `start_session`); an explicit `--model` overrides `--speed`.

6. **Quick deterministic helpers (no model session needed):**
   - `skyphone devices --displays --json` — list devices, resolutions, DPI, and foldable displays.
   - `skyphone open settings|camera|wechat|alipay --device <serial>` — launch apps by alias or package name.
   - `skyphone notifications [--json] [--include-ongoing false] [--package wechat|com.tencent.mm] --device <serial>` — read active phone notifications (newest first).
   - `skyphone nav back|home|recents|notifications --device <serial>` — system navigation.
   - `skyphone connect mumu|ldplayer|nox|bluestacks` or `skyphone pair <ip:pair_port> --connect <ip:port>`.
   - `skyphone run --dry-run` — verify scrcpy video without signing in.
   - Always pass `--device <serial>` when `skyphone devices` shows more than one online device.

## Troubleshooting playbook

| Symptom | Cause & fix |
| --- | --- |
| **HTTP 403 forbidden / plan `free` in `doctor`** | Live Skydive control requires an active paid ChatGPT subscription (**Plus, Pro, and ProMax** all work). On Free or expired sessions, ask the user to sign in with a paid ChatGPT account via `skyphone login --import-codex` (or `skyphone login --force`). Direct MCP tools (`screenshot`, `tap`, `launch_app`) still work without Skydive. |
| **Not signed in / HTTP 401** | Run `skyphone login --import-codex` if `~/.codex/auth.json` exists; otherwise `skyphone login` (browser) or `skyphone login --manual` (SSH/headless). Never print tokens from auth files. |
| **`adb` not found** | macOS: `brew install android-platform-tools`. Debian/Ubuntu: `sudo apt-get install adb`. Or point `SKYPHONE_ADB` / `--adb` to an existing binary (MuMu bundles one at `/Applications/MuMuPlayer.app/Contents/MacOS/MuMuEmulator.app/Contents/MacOS/tools/adb`). |
| **No online devices / `unauthorized`** | Enable Developer Options > USB debugging and accept the RSA prompt on the phone (`adb reconnect` if `unauthorized`). Android 11+ wireless: `skyphone pair <ip:pair_port> --connect <ip:port>`. Emulators: `skyphone connect mumu` (`16384`/`5555`), `ldplayer` (`5555`), `nox` (`62001`), `bluestacks` (`5555`). |
| **Taps/swipes do nothing (video is fine)** | OEM simulated-input permissions: **Xiaomi/Redmi/POCO** enable "USB debugging (Security settings)" (USB 调试（安全设置）); **OPPO/OnePlus/realme** enable USB simulated taps and "Disable permission monitoring" (禁止权限监控); **vivo/iQOO** enable "USB simulated clicks" (USB 模拟点击). Check stderr for `INJECT_EVENTS` / `SecurityException` hints. |
| **Black/blank screen (`FLAG_SECURE`)** | Banking, password, and DRM screens block capture by Android design. Ask the user to enter credentials/complete the secure step manually on the phone; `skyphone` keeps running and resumes as soon as the secure page closes. |
| **Screen off / lockscreen** | `skyphone` wakes the display and swipes up automatically. If a PIN/password/pattern is required, ask the user to unlock it once manually. |
| **Microphone fails on macOS (`--voice --mic computer`)** | Grant Microphone permission to the terminal/IDE in System Settings > Privacy & Security > Microphone, then restart the session — or use `--mic phone` (Android 11+) / `--text`. |
| **Phone microphone unavailable (`--mic phone`)** | Requires Android 11+ and an unlocked device. Some OEM ROMs (Xiaomi/Redmi/POCO, OPPO/OnePlus/realme, vivo/iQOO) require "USB debugging (Security settings)" (USB 调试（安全设置）) or disabling permission monitoring in Developer Options. Do not combine `--mic phone` with `--phone-audio`; iOS only supports `--mic computer`. |
| **TLS reset / timeout on macOS or slow GitHub download** | macOS direct connections often hit IPv6 TLS resets to `chatgpt.com`. Set `HTTPS_PROXY=http://127.0.0.1:<port>` (and `HTTP_PROXY`), then run `skyphone doctor --prefetch`. |
| **Leftover `app_process` or `adb forward` conflicts** | Run `skyphone doctor --fix --device <serial>` to kill orphaned `scrcpy-server` processes and remove stale `localabstract:scrcpy_*` forwards (active `up --daemon` sessions are left untouched). |
| **Codec init loop / H.264 fallback issues** | Pass `--no-codec-fallback` to stop automatic H.264 -> H.265 fallback while diagnosing, or force `--video-codec h265` on `skyphone run` if the device H.264 encoder is broken. |
| **High response latency / slow voice replies** | Use `--speed ultrafast` (`sd-ultrafast`) for lower latency, noting up to **10x quota consumption**; also check `HTTPS_PROXY` routing and USB vs wireless stream tier (`--fps` / `--bitrate`). |

## Cleanup after testing

- Stop any background sessions you started: `skyphone stop --device <serial>` (or `skyphone stop --all` if none were running before).
- Return the phone to a clean state when appropriate: `skyphone nav home --device <serial>`, and close test apps if you opened them.
- Report what you did on the device and anything that still needs the user's manual input.
