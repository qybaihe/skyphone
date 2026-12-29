# Connect an iPhone over USB on Windows

Windows x64 USB support is experimental and opt-in. Build the CLI with
`--features ios` and the desktop app with `--features windows-iphone-usb`.
The standard Windows build keeps both features off. You can use the USB
transport without a Mac, WebDriverAgent or a separate mirroring application.

## Prepare the phone

1. Install Apple's Windows device drivers and check that Apple Mobile Device
   Service is running. Close other mirroring sessions, connect an unlocked
   iPhone with a USB data cable and trust this computer on the phone.
2. Enable Developer Mode and check that a matching developer disk image is
   mounted. See the [pymobiledevice3 troubleshooting guide](https://doronz88.github.io/pymobiledevice3/latest/guides/troubleshooting/).
   Skyphone does not change trust settings, enable Developer Mode or install Apple drivers or disk images.
3. Keep the phone in portrait orientation. Discovery uses Apple's USB service.
   Input also needs the CoreDevice proxy and Indigo HID service. The tested
   device was an iPhone 15 Pro Max on iOS 27.2.1 with Windows 11 x64.
   Other device and OS combinations may lack one of these services.

## Build and install the worker

Use a Windows x64 development shell with Rust, a C/C++ toolchain, CMake,
Node.js 22 or later, npm, Python 3.12 x64 and the [desktop build prerequisites](../CONTRIBUTING.md).
Run these commands from the repository root in PowerShell.

```powershell
$pythonPath = py -3.12 -c "import sys; print(sys.executable)"
.\scripts\windows-ios\build.ps1 -Python $pythonPath
.\target\windows-ios\skyphone-app.exe
```

The script builds the CLI and desktop app and installs the pinned worker
dependencies in `target\windows-ios\runtime`. Keep that directory and the DLLs
beside the executables. The virtual environment depends on the original
Python installation. Run the script again on each target computer.

If you already have an opt-in build, you can configure an isolated interpreter
in the same shell you use to launch Skyphone.

```powershell
py -3.12 -m venv target\usb-dev
$env:SKYPHONE_IOS_PYTHON = (Resolve-Path .\target\usb-dev\Scripts\python.exe).Path
& $env:SKYPHONE_IOS_PYTHON -m pip install -r scripts/windows-ios/requirements.txt
& $env:SKYPHONE_IOS_PYTHON -I -c "import pymobiledevice3, av, PIL"
```

## Use the desktop app

1. Select your iPhone. A single connected device may start previewing
   automatically. Allow a few seconds for the first frame.
2. Local preview needs no sign-in. Turn on **Mouse control** to click or drag
   inside the image. The phone may show a control indicator during preview
   because the local worker opens the HID service at connection time.
3. To share the iPhone screen with Skydive, sign in and choose **Start session**.
   Check for sensitive content first. Remote sessions stream the screen and,
   when voice is enabled, the computer microphone. Stop the session when done.

To check enumeration and video encoding locally without a Skydive session,
run the following commands. Remove device identifiers before sharing output.

```powershell
.\target\windows-ios\skyphone.exe devices --platform ios
.\target\windows-ios\skyphone.exe run --ios --dry-run --dry-run-secs 5
```

## Troubleshooting and limitations

- If the device is missing, check the cable, trust and Apple Mobile Device
  Service. Discovery alone does not verify video or input.
- For a missing module, install the requirements with the exact interpreter
  used by the worker. Check `SKYPHONE_IOS_PYTHON` for an outdated override.
- On iOS 27 or later, Skyphone tries live HEVC video first. It logs the reason
  for falling back to slower DVT screenshots. Check Developer Mode and the disk
  image after a reboot. Restore portrait orientation and reconnect if the
  display size or orientation changes.
- USB text entry supports US ASCII, up to 200 characters per command.
  There is no clipboard sync or phone microphone capture. Mouse control is
  single-touch. Windows USB ignores `SKYPHONE_WDA_URL`. Omit `--wda-url`.

## Input completion and disconnects

Each session owns one Python worker. A successful command reply means the
worker finished its HID calls. It cannot confirm that the target app accepted
the input. The [pinned Indigo HID interface](https://github.com/doronz88/pymobiledevice3/blob/v11.82.0/pymobiledevice3/remote/core_device/hid_service.py#L483-L496)
takes one event type for both positions. This adapter supports synchronized
two-finger paths and ends both contacts together. It does not offer independent
contact cancellation.

Closing the command pipe cancels in-flight work. The worker attempts to lift
active contacts and release held keys before exiting. A broken connection can
prevent cleanup. There is no persistent command log, per-contact receipt or
replay after a reconnect. Inspect the phone before retrying an interrupted action.

## Distribution

The Python worker communicates over private pipes. Review the
[distribution notices](distribution-notices.md), including OpenH264/AVC,
and the licenses of Python, pymobiledevice3, pmd-pytcp, PyAV, FFmpeg and Pillow
before distributing custom builds.
