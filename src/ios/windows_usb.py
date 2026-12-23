"""Private Skyphone USB worker. Python 3.12, pymobiledevice3, PyAV, Pillow.

The parent supplies the selected USB serial. One JSON command per line on stdin.
Stdout carries framed binary packets:
  tag 0: command OK reply
  tag 1: command error reply
  tag 2: pushed JPEG video frame (unsolicited, latest-frame-wins)
  tag 3: fatal video stream error

No HTTP server, shared clipboard, pairing or saved screenshots.
"""
import asyncio
import io
import json
import math
import queue
import struct
import sys
import threading
from contextlib import AsyncExitStack, suppress
from fractions import Fraction

MAX_LINE = 131072
TAG_OK = 0
TAG_ERR = 1
TAG_FRAME = 2
TAG_STREAM_ERR = 3
_TIME_BASE = Fraction(1, 60)


def _write_packet_sync(tag, data=b""):
    sys.stdout.buffer.write(struct.pack("<BI", tag, len(data)) + data)
    sys.stdout.buffer.flush()


def error_text(exc):
    message = f"{type(exc).__name__}: {exc}"
    if isinstance(exc, ModuleNotFoundError):
        message += ". Install scripts/windows-ios/requirements.txt in the USB worker environment"
    return message[:1024]


def warn(message):
    print(message[:1024], file=sys.stderr, flush=True)


def path_for(source, size):
    """Validate a complete W3C contact before sending any part of it."""
    items = source["actions"]
    if (source.get("type") != "pointer" or not 3 <= len(items) <= 256
            or [items[i]["type"] for i in (0, 1, -1)] != ["pointerMove", "pointerDown", "pointerUp"]):
        raise ValueError("Unsupported finger sequence")
    points = []
    for item in [items[0], *items[2:-1]]:
        duration = int(item.get("duration", 0))
        if not 0 <= duration <= 10000:
            raise ValueError("Invalid gesture duration")
        if item["type"] == "pause" and points:
            xy = points[-1][1]
        elif item["type"] == "pointerMove":
            xy = tuple(float(item[k]) / (n - 1) for k, n in zip(("x", "y"), size))
            if not all(0 <= v <= 1 for v in xy):
                raise ValueError("Touch outside current screen")
        else:
            raise ValueError("Unsupported movement")
        points.append((duration / 1000, xy))
    if sum(dt for dt, _ in points) > 11:
        raise ValueError("Gesture too long")
    return points


async def gesture(hid, actions, size):
    from pymobiledevice3.remote.core_device.hid_service import (
        DIGITIZER_EVENT_START, DIGITIZER_EVENT_POSITION, DIGITIZER_EVENT_END,
    )
    sources = actions["actions"]
    if not 1 <= len(sources) <= 2:
        raise ValueError("Expected one or two fingers")
    paths = [path_for(src, size) for src in sources]
    if len(paths) == 2 and [t for t, _ in paths[0]] != [t for t, _ in paths[1]]:
        raise ValueError("Asynchronous pinch is unsupported")
    current = [p[0][1] for p in paths]

    async def emit(event):
        await hid.send_digitizer(*current[0], event, second=current[1] if len(current) > 1 else None)

    try:
        await emit(DIGITIZER_EVENT_START)
        for i in range(1, len(paths[0])):
            duration = paths[0][i][0]
            target = [path[i][1] for path in paths]
            if target == current:
                await asyncio.sleep(duration)
                continue
            origin = current
            steps = max(1, math.ceil(60 * duration))
            for step in range(1, steps + 1):
                await asyncio.sleep(duration / steps)
                current = [tuple(x + (y - x) * step / steps for x, y in zip(a, b))
                           for a, b in zip(origin, target)]
                await emit(DIGITIZER_EVENT_POSITION)
    finally:
        await emit(DIGITIZER_EVENT_END)


def keyboard_codes(text):
    # US HID keyboard usage IDs. Never synthesize an incomplete Unicode string.
    base = "abcdefghijklmnopqrstuvwxyz1234567890\n\x1b\b\t -=[]\\\0;'\x60,./"
    shifted = "ABCDEFGHIJKLMNOPQRSTUVWXYZ!@#$%^&*()" + "\0" * 5 + '_+{}|\0:"~<>?'
    keys = []
    for char in text:
        if char in base and char != "\0":
            keys.append((False, 4 + base.index(char)))
        elif char in shifted and char != "\0":
            keys.append((True, 4 + shifted.index(char)))
        else:
            raise ValueError("USB keyboard accepts US ASCII only")
    return keys


async def press(hid, page, key):
    try:
        await hid.send_button(page, key, 1)
        await asyncio.sleep(0.045)
    finally:
        await hid.send_button(page, key, 2)


def stream_target_size(width, height, edge):
    """Match Skyphone's 16-pixel-aligned stream dimensions."""
    scale = min(1.0, edge / max(width, height))
    if width >= height:
        dst_h = max(16, round(height * scale) & ~15)
        dst_w = max(16, (round(width * scale) + 8) & ~15)
    else:
        dst_w = max(16, round(width * scale) & ~15)
        dst_h = max(16, (round(height * scale) + 8) & ~15)
    return dst_w, dst_h


def crop_content_size(frame_w, frame_h, display_size):
    """Return even-aligned active display region inside a macroblock-padded HEVC frame."""
    if not display_size or display_size[0] <= 0 or display_size[1] <= 0:
        return max(2, frame_w & ~1), max(2, frame_h & ~1)
    scale = min(1.0, frame_w / display_size[0])
    cw = min(frame_w, round(display_size[0] * scale))
    ch = min(frame_h, round(display_size[1] * scale))
    return max(2, cw & ~1), max(2, ch & ~1)


class _PyAvJpegEncoder:
    """Zero-BGRA C pipeline: av.VideoFrame -> crop+scale (libswscale) -> MJPEG."""

    def __init__(self, display_size, edge):
        self._display_size = display_size
        self._edge = edge
        self._key = None
        self._graph = None
        self._mjpeg = None
        self._pts = 0

    def _ensure_pipeline(self, frame):
        crop_w, crop_h = crop_content_size(frame.width, frame.height, self._display_size)
        base_w, base_h = self._display_size or (crop_w, crop_h)
        dst_w, dst_h = stream_target_size(base_w, base_h, self._edge)
        fmt = frame.format.name
        key = (frame.width, frame.height, fmt, crop_w, crop_h, dst_w, dst_h)
        if key == self._key:
            return
        import av
        from av.filter import Graph

        graph = Graph()
        node = graph.add_buffer(
            width=frame.width,
            height=frame.height,
            format=fmt,
            time_base=_TIME_BASE,
        )
        if (crop_w, crop_h) != (frame.width, frame.height):
            crop = graph.add("crop", f"{crop_w}:{crop_h}:0:0")
            node.link_to(crop)
            node = crop
        if (dst_w, dst_h) != (crop_w, crop_h):
            scale = graph.add("scale", f"{dst_w}:{dst_h}:flags=bilinear")
            node.link_to(scale)
            node = scale
        pix = graph.add("format", "yuvj420p")
        node.link_to(pix)
        node = pix
        sink = graph.add("buffersink")
        node.link_to(sink)
        graph.configure()

        if self._mjpeg is None or (self._mjpeg.width, self._mjpeg.height) != (dst_w, dst_h):
            mjpeg = av.codec.CodecContext.create("mjpeg", "w")
            mjpeg.width = dst_w
            mjpeg.height = dst_h
            mjpeg.pix_fmt = "yuvj420p"
            mjpeg.time_base = _TIME_BASE
            mjpeg.qmin = 3
            mjpeg.qmax = 5
            mjpeg.open()
            self._mjpeg = mjpeg
        self._graph = graph
        self._key = key

    def encode(self, frame):
        self._ensure_pipeline(frame)
        frame.pts = self._pts
        frame.time_base = _TIME_BASE
        self._pts += 1
        self._graph.push(frame)
        scaled = self._graph.pull()
        scaled.pts = None
        packets = self._mjpeg.encode(scaled)
        return bytes(packets[-1]) if packets else None


class _FastHevcTranscoder:
    """Multi-threaded slice HEVC decoder emitting scaled JPEG frames directly.

    Replaces pymobiledevice3's HevcToBgraTranscoder to avoid full-resolution BGRA
    conversion, alpha-channel byte slicing, and Pillow resize/JPEG overhead.
    """

    def __init__(self, vps, sps, pps, *, on_frame, on_decode_error=None, display_size=None, edge=1056):
        import av
        from pymobiledevice3.remote.core_device.hevc_rps import parse_sps, remove_emulation_prevention

        sps_state = parse_sps(remove_emulation_prevention(sps[2:]))
        self.width = sps_state.pic_width_in_luma_samples
        self.height = sps_state.pic_height_in_luma_samples
        if self.width <= 0 or self.height <= 0:
            raise RuntimeError(f"Invalid HEVC SPS dimensions {self.width}x{self.height}")

        self._av = av
        self._on_frame = on_frame
        self._on_decode_error = on_decode_error
        self._encoder = _PyAvJpegEncoder(display_size, edge)
        self._emitted_first = False

        self._codec = av.codec.CodecContext.create("hevc", "r")
        # SLICE threading gives zero frame-reordering latency while using all cores.
        self._codec.thread_type = "SLICE"
        self._codec.thread_count = 0
        ps_annexb = b"".join(b"\x00\x00\x00\x01" + nal for nal in (vps, sps, pps))
        with suppress(Exception):
            list(self._codec.decode(av.Packet(ps_annexb)))

        self._inq = queue.Queue(maxsize=8)
        self._stop = threading.Event()
        self._thread = threading.Thread(target=self._run, name="skyphone-hevc-jpeg", daemon=True)
        self._thread.start()

    def feed(self, annexb):
        # Never block the tunnel's event loop (also handles HID). Dropping an
        # access unit can invalidate prediction references, so request an IDR.
        try:
            self._inq.put_nowait(annexb)
        except queue.Full:
            self._fire_decode_error()

    def close(self):
        self._stop.set()
        with suppress(queue.Full):
            self._inq.put_nowait(None)
        self._thread.join(timeout=2.0)

    def _fire_decode_error(self):
        if self._on_decode_error is not None:
            with suppress(Exception):
                self._on_decode_error()

    def _run(self):
        av = self._av
        while not self._stop.is_set():
            try:
                item = self._inq.get(timeout=0.05)
            except queue.Empty:
                continue
            if item is None:
                break
            try:
                frames = list(self._codec.decode(av.Packet(item)))
            except Exception:
                self._fire_decode_error()
                continue
            if not frames:
                self._fire_decode_error()
                continue
            # Decode every AU in order so HEVC references stay intact, but only
            # scale + JPEG-encode when caught up with the latest queued AU.
            if self._emitted_first and not self._inq.empty():
                continue
            try:
                jpeg = self._encoder.encode(frames[-1])
            except Exception:
                self._fire_decode_error()
                continue
            if jpeg:
                self._emitted_first = True
                with suppress(Exception):
                    self._on_frame(jpeg)


class Video:
    """Reuse the pinned library's RTP/HEVC receiver with a fast in-process
    HEVC->JPEG decoder. Never call serve(), bind a VNC port, enable audio,
    or subscribe to the clipboard.
    """

    def __init__(self, rsd, edge=1056, on_jpeg=None, on_error=None):
        from pymobiledevice3.remote.core_device.vnc_server import VncStreamServer
        self.source = VncStreamServer(rsd, decoder="av")
        self.source._loop = asyncio.get_running_loop()
        self.edge = edge
        self._on_jpeg = on_jpeg
        self._on_error = on_error
        self.tasks = []
        self.rsd = rsd
        self.size = None
        self.jpeg = None

    def _make_transcoder(self, vps, sps, pps, *, on_frame, on_decode_error=None):
        return _FastHevcTranscoder(
            vps,
            sps,
            pps,
            on_frame=on_frame,
            on_decode_error=on_decode_error,
            display_size=self.size,
            edge=self.edge,
        )

    def _deliver_jpeg(self, jpeg):
        v = self.source
        self.jpeg = jpeg
        v._frames_emitted += 1
        if not v._ready.is_set():
            v._ready.set()
        if v._keyframe_required and v._idr_observed:
            v._keyframe_required = False
            v._idr_observed = False
            v._fir_attempts = 0
            v._cap_warned = False
        if self._on_jpeg is not None:
            self._on_jpeg(jpeg)

    def _on_frame_from_worker(self, jpeg, _width, _height):
        loop = self.source._loop
        if loop is not None:
            loop.call_soon_threadsafe(self._deliver_jpeg, jpeg)

    async def _watch_loop(self):
        v = self.source
        loop = asyncio.get_running_loop()
        while True:
            await asyncio.sleep(0.25)
            try:
                self.check_display()
            except Exception as exc:
                if self._on_error is not None:
                    self._on_error(str(exc))
                return
            # Sticky recovery re-arm if a decode error didn't receive its IDR.
            now = loop.time()
            if (
                v._keyframe_required
                and not v._refresh_pending
                and v._transcoder is not None
                and v._rtcp_dest is not None
                and (now - v._last_refresh_t) >= 1.0
            ):
                v._fir_attempts += 1
                if v._fir_attempts >= 8:
                    v._keyframe_required = False
                    v._idr_observed = False
                    v._fir_attempts = 0
                else:
                    v._fire_decoder_refresh(now, reason="re-arm")

    async def start(self):
        from pymobiledevice3.remote.core_device.device_info import DeviceInfoService, select_display
        async with DeviceInfoService(self.rsd) as info:
            display = select_display(await info.get_display_info())
        v = self.source
        v._apply_display(display)
        if not v._display_size:
            raise ValueError("No display mode")
        self.size = v._display_size
        v._transcoder_cls = self._make_transcoder
        v._on_frame_from_worker = self._on_frame_from_worker
        await v._start_video()
        self.tasks = [
            asyncio.create_task(v._display_monitor_loop()),
            asyncio.create_task(self._watch_loop()),
        ]
        await asyncio.wait_for(v._ready.wait(), timeout=5)

    async def close(self):
        for task in self.tasks:
            task.cancel()
        await asyncio.gather(*self.tasks, return_exceptions=True)
        await self.source._stop_video()

    def check_display(self):
        v = self.source
        if v._rotation or v._display_size != self.size:
            raise ValueError("Keep iPhone in portrait orientation and reconnect")
        if v._feed_task is None or v._feed_task.done():
            raise RuntimeError("Video disconnected")

    async def capture(self, edge):
        self.check_display()
        if self.jpeg is None:
            raise RuntimeError("No video frame available")
        return self.jpeg

    def encode(self, frame, w, h, edge):
        from PIL import Image
        # The HEVC decoder includes alignment padding on the right/bottom.
        # Respect the real stride when reading the unpadded portion.
        width = min(w, self.size[0])
        height = min(h, round(width * self.size[1] / self.size[0]))
        img = Image.frombytes("RGB", (width, height), frame, "raw", "BGRX", 4 * w, 1)
        return encode_jpeg(img, edge)


def encode_jpeg(image, edge):
    from PIL import Image
    # Match the 16-pixel alignment required by Skyphone's OpenH264 path.
    width, height = stream_target_size(image.width, image.height, edge)
    resized = image if (image.width, image.height) == (width, height) else image.resize(
        (width, height), Image.Resampling.BILINEAR, reducing_gap=2.0
    )
    if resized.mode != "RGB":
        resized = resized.convert("RGB")
    out = io.BytesIO()
    resized.save(out, "JPEG", quality=82)
    return out.getvalue()


class Phone:
    def __init__(self, rsd, screenshots, hid, edge):
        self.rsd, self.screenshots, self.hid = rsd, screenshots, hid
        self.edge = max(320, min(edge or 1056, 4096))
        self.size = None
        self.first = None
        self.video = None

    async def capture(self):
        if self.video:
            return await self.video.capture(self.edge)
        raw = await self.screenshots.get_screenshot()
        return await asyncio.to_thread(self._encode_screenshot, raw)

    def _encode_screenshot(self, raw):
        from PIL import Image
        with Image.open(io.BytesIO(raw)) as image:
            if self.size and self.size != image.size:
                raise ValueError("Display changed; reconnect iPhone")
            self.size = image.size
            if image.width > image.height:
                raise ValueError("Use portrait orientation for iPhone USB")
            return encode_jpeg(image, self.edge)

    async def command(self, name, *args):
        if name == "screen":
            self.first = await self.capture()
            return json.dumps(self.size).encode()
        if self.size is None:
            raise ValueError("No display geometry")
        if name == "frame":
            if self.first is not None:
                result, self.first = self.first, None
                return result
            return await self.capture()
        if self.video:
            self.video.check_display()
        if name == "gesture":
            await gesture(self.hid, args[0], self.size)
        elif name == "home":
            await press(self.hid, 0x0C, 0x40)
        elif name == "launch":
            from pymobiledevice3.remote.core_device.app_service import AppServiceService
            async with AppServiceService(self.rsd) as apps:
                await apps.launch_application(args[0], kill_existing=False)
        elif name == "text":
            if len(args[0]) > 200:
                raise ValueError("Split USB keyboard input into at most 200 characters")
            for shift, code in keyboard_codes(args[0]):
                try:
                    if shift:
                        await self.hid.send_button(7, 0xE1, 1)
                    await press(self.hid, 7, code)
                finally:
                    if shift:
                        await self.hid.send_button(7, 0xE1, 2)
        else:
            raise ValueError("Unknown USB command")
        return b""


async def usb_provider(serial):
    from pymobiledevice3.lockdown import create_using_usbmux
    from pymobiledevice3.remote.tunnel_service import CoreDeviceTunnelProxy
    from pymobiledevice3.remote.userspace_tunnel import TunnelProvider
    lockdown = await create_using_usbmux(serial=serial, connection_type="USB", autopair=False,
                                         usbmux_address="127.0.0.1:27015")
    try:
        if not lockdown.paired:
            raise RuntimeError("Unlock iPhone and trust this PC")
        return TunnelProvider(await CoreDeviceTunnelProxy.create(lockdown), lockdown)
    except BaseException:
        await lockdown.close()
        raise


async def run(serial, edge):
    from pymobiledevice3.remote.userspace_tunnel import UserspaceRsdTunnel
    from pymobiledevice3.remote.core_device.hid_service import IndigoHIDService
    from pymobiledevice3.services.dvt.instruments.dvt_provider import DvtProvider
    from pymobiledevice3.services.dvt.instruments.screenshot import Screenshot

    write_lock = asyncio.Lock()
    frame_ready = asyncio.Event()
    stream_started = asyncio.Event()
    fatal_event = asyncio.Event()
    latest_frame = [None]
    fatal_msg = [None]

    async def send_packet(tag, data=b""):
        async with write_lock:
            await asyncio.to_thread(_write_packet_sync, tag, data)

    def on_video_jpeg(jpeg):
        latest_frame[0] = jpeg
        frame_ready.set()

    def on_stream_error(msg):
        if fatal_msg[0] is None:
            fatal_msg[0] = msg
            fatal_event.set()
            frame_ready.set()

    async with AsyncExitStack() as stack:
        rsd = await stack.enter_async_context(
            UserspaceRsdTunnel(provider_factory=lambda: usb_provider(serial)))
        if rsd.udid.replace("-", "").lower() != serial.replace("-", "").lower():
            raise RuntimeError("Unexpected USB device")
        hid = await stack.enter_async_context(IndigoHIDService(rsd))
        phone = Phone(rsd, None, hid, edge)
        if int(rsd.product_version.split(".")[0]) >= 27:
            video = Video(rsd, edge=phone.edge, on_jpeg=on_video_jpeg, on_error=on_stream_error)
            try:
                await asyncio.wait_for(video.start(), 10)
            except Exception as exc:
                warn(f"HEVC video unavailable, falling back to DVT screenshots: {error_text(exc)}")
                with suppress(Exception):
                    await video.close()
                # The abandoned live stream must not poison the DVT fallback.
                fatal_msg[0] = None
                fatal_event.clear()
                latest_frame[0] = None
                frame_ready.clear()
            else:
                stack.push_async_callback(video.close)
                phone.size = video.size
                phone.video = video
        if not phone.video:
            dvt = await stack.enter_async_context(DvtProvider(rsd))
            phone.screenshots = await stack.enter_async_context(Screenshot(dvt))

        async def push_frames():
            await stream_started.wait()
            if phone.first is not None:
                first, phone.first = phone.first, None
                if latest_frame[0] is first:
                    latest_frame[0] = None
                    frame_ready.clear()
                await send_packet(TAG_FRAME, first)
            if phone.video:
                while not fatal_event.is_set():
                    await frame_ready.wait()
                    frame_ready.clear()
                    if fatal_event.is_set():
                        break
                    jpeg = latest_frame[0]
                    latest_frame[0] = None
                    if jpeg is not None:
                        await send_packet(TAG_FRAME, jpeg)
            else:
                while not fatal_event.is_set():
                    # Leave room for input traffic on the shared DVT tunnel.
                    await asyncio.sleep(1 / 15)
                    try:
                        jpeg = await phone.capture()
                    except Exception as exc:
                        on_stream_error(error_text(exc))
                        break
                    await send_packet(TAG_FRAME, jpeg)
            if fatal_msg[0] is not None:
                await send_packet(TAG_STREAM_ERR, fatal_msg[0].encode()[:1024])

        async def read_line():
            return await asyncio.to_thread(sys.stdin.buffer.readline, MAX_LINE + 1)

        await serve(phone, read_line, send_packet, stream_started, push_frames)


async def serve(phone, read_line, send_packet, stream_started, push_frames):
    """Read ahead while the single in-flight command runs so EOF can cancel it."""
    lines = asyncio.Queue(maxsize=1)

    async def read_input():
        while line := await read_line():
            if len(line) > MAX_LINE or not line.endswith(b"\n"):
                raise ValueError("Invalid command length")
            await lines.put(line)

    async def commands():
        while True:
            line = await lines.get()
            try:
                request = json.loads(line)
                if not isinstance(request, list) or not request or not isinstance(request[0], str):
                    raise ValueError("Expected a command array")
                data = await phone.command(*request)
            except Exception as exc:
                await send_packet(TAG_ERR, error_text(exc).encode())
                continue
            await send_packet(TAG_OK, data)
            if request[0] == "screen":
                stream_started.set()

    tasks = [asyncio.create_task(fn()) for fn in (read_input, commands, push_frames)]
    try:
        done, _ = await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
        for task in done:
            task.result()
    finally:
        # Wait for the key-up / Shift-up / contact-end finally blocks on EOF.
        for task in tasks:
            task.cancel()
        await asyncio.gather(*tasks, return_exceptions=True)


if __name__ == "__main__":
    try:
        asyncio.run(run(sys.argv[1], int(sys.argv[2])))
    except Exception as exc:
        _write_packet_sync(TAG_STREAM_ERR, error_text(exc).encode())
