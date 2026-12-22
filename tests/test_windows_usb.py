"""USB worker unit tests. No devices, credentials or network required."""
import asyncio
import io
import sys
import unittest
from pathlib import Path
from unittest.mock import AsyncMock

from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "src" / "ios"))
from windows_usb import (  # noqa: E402
    Video,
    _PyAvJpegEncoder,
    crop_content_size,
    gesture,
    keyboard_codes,
    path_for,
    stream_target_size,
)


def finger(x, y, *intermediate):
    return {"type": "pointer", "actions": [
        {"type": "pointerMove", "x": x, "y": y},
        {"type": "pointerDown"},
        *intermediate,
        {"type": "pointerUp"},
    ]}


class TouchTests(unittest.TestCase):
    def test_full_size_endpoints(self):
        self.assertEqual(path_for(finger(0, 0), (1290, 2796))[0][1], (0, 0))
        self.assertEqual(path_for(finger(1289, 2795), (1290, 2796))[0][1], (1, 1))

    def test_invalid_path_never_sends_down(self):
        for x in (-1, 100, float("nan"), float("inf")):
            source = finger(1, 1, {"type": "pointerMove", "x": x, "y": 10})
            hid = AsyncMock()
            with self.assertRaises(ValueError):
                asyncio.run(gesture(hid, {"actions": [source]}, (100, 200)))
            hid.send_digitizer.assert_not_called()

    def test_tap_and_swipe(self):
        from pymobiledevice3.remote.core_device.hid_service import (
            DIGITIZER_EVENT_START, DIGITIZER_EVENT_POSITION, DIGITIZER_EVENT_END,
        )
        for step in [{"type": "pause", "duration": 1},
                     {"type": "pointerMove", "x": 80, "y": 150, "duration": 25}]:
            hid = AsyncMock()
            asyncio.run(gesture(hid, {"actions": [finger(50, 100, step)]}, (101, 201)))
            calls = hid.send_digitizer.await_args_list
            self.assertEqual(calls[0].args, (0.5, 0.5, DIGITIZER_EVENT_START))
            self.assertEqual(calls[-1].args[2], DIGITIZER_EVENT_END)
            if step["type"] == "pointerMove":
                self.assertEqual(calls[-2].args, (0.8, 0.75, DIGITIZER_EVENT_POSITION))
                self.assertEqual(calls[-1].args[:2], (0.8, 0.75))

    def test_failed_move_still_lifts_finger(self):
        hid = AsyncMock()
        hid.send_digitizer.side_effect = [None, OSError(), None]
        source = finger(0, 0, {"type": "pointerMove", "x": 3, "y": 2, "duration": 5})
        with self.assertRaises(OSError):
            asyncio.run(gesture(hid, {"actions": [source]}, (100, 200)))
        self.assertEqual(hid.send_digitizer.await_count, 3)

    def test_keyboard(self):
        self.assertEqual(keyboard_codes("aA5#\n\b"), [
            (False, 4), (True, 4), (False, 34), (True, 32), (False, 40), (False, 42)])
        with self.assertRaises(ValueError):
            keyboard_codes("abc你好")

    def test_stride_padding_not_in_preview(self):
        red, green = b"\0\0\xff\xff", b"\0\xff\0\xff"
        raw = (red * 64 + green * 16) * 128 + green * 80 * 16
        video = Video.__new__(Video)
        video.size = (64, 128)
        jpeg = video.encode(raw, 80, 144, 1056)
        image = Image.open(io.BytesIO(jpeg))
        self.assertEqual(image.size, (64, 128))
        self.assertGreater(image.getpixel((63, 127))[0], 240)

    def test_pyav_encoder_crops_padding_and_scales_to_stream_size(self):
        import av

        self.assertEqual(stream_target_size(1290, 2796, 1056), (480, 1056))
        self.assertEqual(crop_content_size(1296, 2816, (1290, 2796)), (1290, 2796))
        # Mid-stream resolution collapse keeps aspect ratio and even dimensions.
        self.assertEqual(crop_content_size(648, 1408, (1290, 2796)), (648, 1404))

        # Construct a red 64x128 active region padded with green to 80x144.
        rgb_img = Image.new("RGB", (80, 144), (0, 255, 0))
        rgb_img.paste(Image.new("RGB", (64, 128), (255, 0, 0)), (0, 0))
        frame = av.VideoFrame.from_image(rgb_img).reformat(format="yuvj420p")
        enc = _PyAvJpegEncoder((64, 128), 1056)
        jpeg = enc.encode(frame)
        self.assertTrue(jpeg.startswith(b"\xff\xd8"))
        out = Image.open(io.BytesIO(jpeg))
        self.assertEqual(out.size, (64, 128))
        self.assertGreater(out.getpixel((32, 64))[0], 240)
        self.assertGreater(out.getpixel((63, 127))[0], 200)
        self.assertLess(out.getpixel((63, 127))[1], 40)

        # Scaled full iPhone frame preserves full-range luma and produces 480x1056 JPEG.
        full = av.VideoFrame(1296, 2816, "yuvj420p")
        ls = full.planes[0].line_size
        full.planes[0].update(b"\xff" * (ls * 1408) + b"\x00" * (ls * 1408))
        full.planes[1].update(b"\x80" * full.planes[1].buffer_size)
        full.planes[2].update(b"\x80" * full.planes[2].buffer_size)
        enc_full = _PyAvJpegEncoder((1290, 2796), 1056)
        jpeg_full = enc_full.encode(full)
        out_full = Image.open(io.BytesIO(jpeg_full))
        self.assertEqual(out_full.size, (480, 1056))
        self.assertGreater(out_full.getpixel((200, 100))[0], 250)
        self.assertLess(out_full.getpixel((200, 900))[0], 5)


if __name__ == "__main__":
    unittest.main()
