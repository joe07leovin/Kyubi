"""Kyubi's mark for the installers is made from the logo, in the sizes and formats they take."""
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[2]


class BrandImages(unittest.TestCase):
    def test_the_mark_is_made_in_every_size_and_format_the_installers_take(self):
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder)
            subprocess.run([sys.executable, str(ROOT / "tools/brand_images.py"), folder], check=True,
                           stdout=subprocess.DEVNULL)
            ico = Image.open(out / "kyubi.ico")
            self.assertEqual(ico.info["sizes"], {(s, s) for s in (16, 20, 24, 32, 48, 64, 128, 256)})
            side, header = Image.open(out / "side.bmp"), Image.open(out / "header.bmp")
            self.assertEqual((side.format, side.size), ("BMP", (164, 314)))
            self.assertEqual((header.format, header.size), ("BMP", (150, 57)))
            self.assertEqual(Image.open(out / "kyubi.icns").format, "ICNS")
            for size in (16, 32, 48, 256):
                png = Image.open(out / f"hicolor/{size}x{size}/apps/kyubi.png")
                self.assertEqual(png.size, (size, size))
                # The fox is drawn: some pixels opaque, the corners clear.
                alpha = png.getchannel("A")
                self.assertGreater(alpha.getextrema()[1], 200)
                self.assertEqual(alpha.getpixel((0, 0)), 0)
            self.assertEqual((out / "hicolor/scalable/apps/kyubi.svg").read_bytes(),
                             (ROOT / "docs/designs/logo/kyubi-light.svg").read_bytes())
            # Quiet: the side image's ground is one flat colour (no gradient) at its edges.
            ground = {side.getpixel((x, y)) for x in (0, 163) for y in (0, 313)}
            self.assertEqual(len(ground), 1, ground)


if __name__ == "__main__":
    unittest.main()
