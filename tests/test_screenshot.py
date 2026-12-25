import base64
import io
import unittest

from PIL import Image
from PyQt6.QtGui import QImage

from app.core.image_utils import prepare_qimage


class ScreenshotTests(unittest.TestCase):
    def test_large_opaque_clipboard_image_reduces_upload(self):
        data = io.BytesIO()
        Image.effect_noise((1600, 900), 30).convert("RGBA").save(data, "PNG")
        payload = prepare_qimage(QImage.fromData(data.getvalue()))
        self.assertLess(payload.byte_size, len(data.getvalue()) * 0.75)
        self.assertEqual((payload.width, payload.height), (1600, 900))

    def test_transparent_pixels_and_colours_survive(self):
        image = QImage(21, 12, QImage.Format.Format_ARGB32)
        image.fill(0x00FFFFFF)
        image.setPixel(2, 3, 0xFFDD8044)
        payload = prepare_qimage(image)
        raw = base64.b64decode(payload.data_url.split(",", 1)[1])
        with Image.open(io.BytesIO(raw)) as result:
            self.assertEqual(result.getpixel((0, 0))[3], 0)
            self.assertEqual(result.getpixel((2, 3)), (221, 128, 68, 255))
