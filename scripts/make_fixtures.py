"""Generate the tricky-image test set in fixtures/.

Each image has an asymmetric pattern (red block top-left, blue bar along the top)
so a wrong rotation or mirror shows up in pixel comparisons.
Run: python scripts/make_fixtures.py
"""
import struct
import zlib
from pathlib import Path

import numpy as np
from PIL import Image

OUT = Path(__file__).resolve().parent.parent / "fixtures"
OUT.mkdir(exist_ok=True)


def pattern(w, h):
    y, x = np.mgrid[0:h, 0:w]
    img = np.zeros((h, w, 3), np.uint8)
    img[..., 0] = (x * 255 // max(w - 1, 1)).astype(np.uint8)
    img[..., 1] = (y * 255 // max(h - 1, 1)).astype(np.uint8)
    img[..., 2] = 128
    img[: h // 4, : w // 4] = (220, 30, 30)        # red block: top-left marker
    img[: max(h // 20, 2), :] = (30, 60, 220)      # blue bar: top edge marker
    return Image.fromarray(img, "RGB")


def save_rotated_exif(base, name, orientation):
    """Store pixels so that applying `orientation` shows `base` upright."""
    inverse = {
        2: Image.Transpose.FLIP_LEFT_RIGHT,
        3: Image.Transpose.ROTATE_180,
        4: Image.Transpose.FLIP_TOP_BOTTOM,
        5: Image.Transpose.TRANSPOSE,
        6: Image.Transpose.ROTATE_90,
        7: Image.Transpose.TRANSVERSE,
        8: Image.Transpose.ROTATE_270,
    }[orientation]
    stored = base.transpose(inverse)
    exif = Image.Exif()
    exif[0x0112] = orientation
    stored.save(OUT / name, "JPEG", quality=92, exif=exif.tobytes())


def main():
    base = pattern(1200, 900)

    base.save(OUT / "01_baseline.jpg", "JPEG", quality=92)
    base.save(OUT / "02_progressive.jpg", "JPEG", quality=90, progressive=True)
    for o in range(2, 9):
        save_rotated_exif(base, f"03_exif_orient_{o}.jpg", o)
    base.convert("CMYK").save(OUT / "04_cmyk.jpg", "JPEG", quality=92)
    base.convert("L").save(OUT / "05_grayscale.jpg", "JPEG", quality=92)

    rgba = base.convert("RGBA")
    a = np.array(rgba)
    a[..., 3] = np.linspace(0, 255, a.shape[1], dtype=np.uint8)[None, :]
    Image.fromarray(a, "RGBA").save(OUT / "06_transparent.png")

    arr16 = (np.array(base.convert("L"), np.uint16) * 257)
    Image.fromarray(arr16).save(OUT / "07_16bit_gray.png")

    base.save(OUT / "08_lossless.webp", "WEBP", lossless=True)
    base.save(OUT / "09_image.bmp", "BMP")
    base.save(OUT / "10_image.tiff", "TIFF", compression="tiff_lzw")
    base.convert("P", palette=Image.Palette.ADAPTIVE).save(OUT / "11_palette.gif")
    pattern(900, 1600).save(OUT / "12_portrait_tall.png")

    # ~100 MP scan stand-in (12000 x 8500), saved as JPEG
    pattern(12000, 8500).save(OUT / "13_huge_scan.jpg", "JPEG", quality=85)

    try:
        import pillow_heif
        pillow_heif.register_heif_opener()
        base.save(OUT / "14_iphone.heic", "HEIF", quality=90)
    except Exception as e:  # HEIC is optional
        print("skip heic:", e)

    # Photo-like noise so file sizes are realistic (synthetic gradients compress too well)
    rng = np.random.default_rng(7)
    noisy = np.clip(np.array(pattern(3000, 2000), np.int16) + rng.normal(0, 18, (2000, 3000, 3)), 0, 255)
    noisy = Image.fromarray(noisy.astype(np.uint8), "RGB")
    noisy.save(OUT / "16_photo_like.jpg", "JPEG", quality=90)
    noisy.save(OUT / "17_photo_like.png")

    # "Image bomb": a 100-byte PNG whose header claims 50000 x 50000 pixels.
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    bomb = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 50000, 50000, 8, 2, 0, 0, 0))
    bomb += chunk(b"IDAT", zlib.compress(b"\x00" * 64)) + chunk(b"IEND", b"")
    (OUT / "18_bomb.png").write_bytes(bomb)

    (OUT / "15_corrupt.jpg").write_bytes(b"\xff\xd8\xff\xe0 not really a jpeg" + b"\x00" * 64)
    print("fixtures written to", OUT)


if __name__ == "__main__":
    main()
