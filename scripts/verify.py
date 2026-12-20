"""Checks Folia's PDFs with tools other than Folia itself.

  python scripts/verify.py            # full run (needs: pillow numpy pikepdf pymupdf img2pdf psutil)
  python scripts/verify.py --quick    # skip the 200-image batch test

Checks:
  1. qpdf (via pikepdf) finds no structural problems.
  2. Embedded JPEGs are byte-identical to the input files (SHA-256).
  3. Each page rendered by MuPDF matches its source image (upright, not mirrored,
     colours correct), and sits centred inside the margins.
  4. Damaged and unsupported files fail with a clear message.
  4b. Display P3 photos keep their colour profile, stored once per PDF, and a
     colour-managed viewer shows the converted colours. Broken profiles are ignored.
  5. File size compared with img2pdf, a well-known lossless converter.
  6. Lossy quality levels: size and fidelity.
  7. One-PDF-per-image mode names files correctly.
  8. A 200-image batch: time and peak memory.
"""
import hashlib
import io
import json
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import fitz  # PyMuPDF
import img2pdf
import numpy as np
import pikepdf
from PIL import Image, ImageOps

Image.MAX_IMAGE_PIXELS = None
ROOT = Path(__file__).resolve().parent.parent
FIX = ROOT / "fixtures"
TARGET = ROOT / "src-tauri" / "target" / "release" / "examples" / "convert.exe"
MM = 72 / 25.4
results = []


def check(name, ok, detail=""):
    results.append(ok)
    print(f"  [{'PASS' if ok else 'FAIL'}] {name}{'  ' + detail if detail else ''}")


def run(args):
    p = subprocess.run([str(TARGET), *map(str, args)], capture_output=True, text=True)
    return p.returncode, (json.loads(p.stdout) if p.returncode == 0 else p.stderr.strip())


def upright(path):
    """Source image as a viewer shows it: EXIF applied, alpha over white, RGB."""
    im = ImageOps.exif_transpose(Image.open(path))
    if im.mode in ("RGBA", "LA", "P"):
        im = im.convert("RGBA")
        bg = Image.new("RGBA", im.size, "white")
        im = Image.alpha_composite(bg, im)
    if im.mode == "I;16":
        im = Image.fromarray((np.array(im) >> 8).astype(np.uint8))
    return im.convert("RGB")


def page_crop(page, dpi=60):
    """Renders the page and returns (crop of the image area, image rect, page rect)."""
    xref = page.get_images()[0][0]
    rect = page.get_image_rects(xref)[0]
    pix = page.get_pixmap(dpi=dpi, clip=rect, colorspace=fitz.csRGB, alpha=False)
    return Image.frombytes("RGB", (pix.width, pix.height), pix.samples), rect, page.rect


TRANSFORMS = [None, *Image.Transpose]


def diff(a, b):
    return float(np.abs(np.asarray(a, np.int16) - np.asarray(b, np.int16)).mean())


def compare_page(page, src, margin_mm):
    crop, rect, prect = page_crop(page)
    exp = upright(src)
    scores = {}
    for t in TRANSFORMS:
        e = exp if t is None else exp.transpose(t)
        scores[t] = diff(crop, e.resize(crop.size, Image.BILINEAR))
    best = min(scores, key=scores.get)
    m = margin_mm * MM
    inside = rect.x0 >= m - 0.5 and rect.y0 >= m - 0.5 and rect.x1 <= prect.width - m + 0.5 and rect.y1 <= prect.height - m + 0.5
    centred = abs(rect.x0 - (prect.width - rect.x1)) < 0.5 and abs(rect.y0 - (prect.height - rect.y1)) < 0.5
    fills = abs(rect.x0 - m) < 0.5 or abs(rect.y0 - m) < 0.5
    return best is None, scores[None], inside and centred and fills, rect, prect


def psnr(a, b):
    mse = np.mean((np.asarray(a, np.float64) - np.asarray(b, np.float64)) ** 2)
    return 99.0 if mse == 0 else 10 * np.log10(255 ** 2 / mse)


def check_color_profiles(tmp):
    print("\n4b. Colour profiles (Display P3 photos)")
    from PIL import ImageCms

    p3 = (FIX / "display_p3.icc").read_bytes()
    jpg, png, bad = FIX / "19_p3_photo.jpg", FIX / "20_p3_photo.png", FIX / "21_badicc.jpg"
    out = tmp / "p3.pdf"
    code, res = run(["--quality", "original", "--margin", 0, "--out", out, jpg, png, jpg, bad])
    check("P3 photos convert", code == 0, "" if code == 0 else res)
    with pikepdf.open(out) as pdf:
        spaces = [next(iter(pg.images.values())).ColorSpace for pg in pdf.pages]
        tagged = [cs for cs in spaces[:3] if isinstance(cs, pikepdf.Array) and cs[0] == "/ICCBased"]
        check("P3 JPEG and PNG pages use the embedded profile", len(tagged) == 3, str(spaces[:3])[:120])
        if tagged:
            check("profile in the PDF is identical to the original", tagged[0][1].read_bytes() == p3)
            check("shared profile stored once for 3 pages", len({cs[1].objgen for cs in tagged}) == 1)
        check("broken profile ignored (plain RGB)", spaces[3] == "/DeviceRGB", str(spaces[3]))
        raw = next(iter(pdf.pages[0].images.values())).read_raw_bytes()
        check("P3 JPEG still embedded byte-for-byte", raw == jpg.read_bytes())

    # MuPDF with colour management on should show P3 colours converted to sRGB,
    # i.e. closer to a proper P3 -> sRGB conversion than to the raw numbers.
    src = Image.open(jpg).convert("RGB")
    converted = ImageCms.profileToProfile(
        src, ImageCms.ImageCmsProfile(io.BytesIO(p3)), ImageCms.createProfile("sRGB"), outputMode="RGB"
    )
    fitz.TOOLS.set_icc(True)
    try:
        crop, _, _ = page_crop(fitz.open(out)[0])
    finally:
        fitz.TOOLS.set_icc(False)
    to_converted = diff(crop, converted.resize(crop.size, Image.BILINEAR))
    to_raw = diff(crop, src.resize(crop.size, Image.BILINEAR))
    check(
        "viewer applies the profile (matches P3->sRGB, not the raw values)",
        to_converted < 6 and to_converted < to_raw / 2,
        f"diff vs converted {to_converted:.1f}, vs raw {to_raw:.1f}",
    )

    code, _ = run(["--quality", "medium", "--margin", 0, "--out", tmp / "p3m.pdf", jpg])
    with pikepdf.open(tmp / "p3m.pdf") as pdf:
        cs = next(iter(pdf.pages[0].images.values())).ColorSpace
    check("Print quality keeps the profile", isinstance(cs, pikepdf.Array) and cs[0] == "/ICCBased", str(cs)[:60])


def main():
    quick = "--quick" in sys.argv
    tmp = Path(tempfile.mkdtemp(prefix="folia-verify-"))
    images = {".jpg", ".png", ".webp", ".bmp", ".tiff", ".gif"}  # ignores stray PDFs left in fixtures/
    # P3 photos render differently on purpose (colour managed); they get their own checks.
    good = sorted(
        p for p in FIX.iterdir()
        if p.suffix.lower() in images and not any(s in p.name for s in ("corrupt", "bomb", "_p3_"))
    )
    margin = 10

    print("\n1-3. All fixtures into one PDF (original quality, 10 mm margin, auto orientation)")
    out = tmp / "all.pdf"
    code, res = run(["--quality", "original", "--margin", margin, "--out", out, *good])
    check("conversion succeeded", code == 0, str(res) if code else f"{res['bytes']/1e6:.1f} MB in {res['ms']} ms")
    # attempt_recovery=False: a broken xref table raises instead of being silently repaired.
    with pikepdf.open(out, attempt_recovery=False) as pdf:
        problems = (getattr(pdf, "check_pdf_syntax", None) or pdf.check)()
        check("qpdf structural check", not problems, "; ".join(map(str, problems))[:200])
        check("page count", len(pdf.pages) == len(good), f"{len(pdf.pages)} pages")
        for page, src in zip(pdf.pages, good):
            if src.suffix.lower() == ".jpg":
                raw = next(iter(page.images.values())).read_raw_bytes()
                same = hashlib.sha256(raw).digest() == hashlib.sha256(src.read_bytes()).digest()
                check(f"{src.name}: JPEG embedded byte-for-byte", same)
    doc = fitz.open(out)
    for page, src in zip(doc, good):
        ok_orient, score, ok_layout, rect, prect = compare_page(page, src, margin)
        tol = 25 if "cmyk" in src.name else 6
        landscape = prect.width > prect.height
        exp_land = upright(src).width > upright(src).height
        check(
            f"{src.name}: renders upright and matches source",
            ok_orient and score < tol,
            f"mean diff {score:.1f}/255",
        )
        check(f"{src.name}: centred within margins, {'landscape' if landscape else 'portrait'}", ok_layout and landscape == exp_land)
    doc.close()

    print("\n4. Damaged and unsupported files")
    code, err = run(["--out", tmp / "bad.pdf", FIX / "15_corrupt.jpg"])
    check("damaged JPEG fails clearly", code != 0 and "damaged" in err, err)
    code, err = run(["--out", tmp / "heic.pdf", FIX / "14_iphone.heic"])
    check("HEIC explains it isn't supported", code != 0 and "HEIC" in err, err)
    check("no partial PDF left behind", not (tmp / "bad.pdf").exists() and not list(tmp.glob("*.part")))
    code, err = run(["--out", tmp / "bomb.pdf", FIX / "18_bomb.png"])
    check("image bomb (tiny file, 50000x50000 header) rejected", code != 0 and "too large" in err, err)
    victim = tmp / "notes.txt"
    victim.write_text("keep me")
    code, err = run(["--out", victim, FIX / "01_baseline.jpg"])
    check("refuses to write a non-.pdf file", code != 0 and victim.read_text() == "keep me", err)

    check_color_profiles(tmp)

    print("\n5. Size vs img2pdf (both lossless)")
    print(f"  {'file':26} {'Folia':>10} {'img2pdf':>10}")
    for src in good:
        code, res = run(["--quality", "original", "--margin", 0, "--out", tmp / "one.pdf", src])
        try:
            ref = len(img2pdf.convert(str(src), layout_fun=img2pdf.get_fixed_dpi_layout_fun((300, 300))))
        except Exception as e:
            ref = None
        print(f"  {src.name:26} {res['bytes']/1024:>8.0f}KB {('%8.0fKB' % (ref/1024)) if ref else '   refused':>10}")

    print("\n6. Quality levels on a 3000x2000 photo")
    src = FIX / "16_photo_like.jpg"
    exp = upright(src)
    for q in ["original", "high", "medium", "low"]:
        code, res = run(["--quality", q, "--margin", 0, "--out", tmp / f"q_{q}.pdf", src])
        with pikepdf.open(tmp / f"q_{q}.pdf") as pdf:
            img = pikepdf.PdfImage(next(iter(pdf.pages[0].images.values()))).as_pil_image().convert("RGB")
        score = psnr(img.resize(exp.size), exp) if img.size != exp.size else psnr(img, exp)
        print(f"  {q:9} {res['bytes']/1024:>7.0f} KB  {img.width}x{img.height}  PSNR {score:.1f} dB")
    src = FIX / "17_photo_like.png"
    for q in ["original", "medium"]:
        code, res = run(["--quality", q, "--margin", 0, "--out", tmp / f"p_{q}.pdf", src])
        print(f"  PNG {q:9} {res['bytes']/1024:>7.0f} KB  (PNG file is {src.stat().st_size/1024:.0f} KB)")

    print("\n7. One PDF per image")
    d = tmp / "each"
    d.mkdir()
    picks = [FIX / "01_baseline.jpg", FIX / "06_transparent.png", FIX / "01_baseline.jpg"]
    code, res = run(["--dir", d, *picks])
    names = sorted(p.name for p in d.iterdir())
    check("one file per image, duplicates numbered", names == ["01_baseline (2).pdf", "01_baseline.pdf", "06_transparent.pdf"], ", ".join(names))

    if not quick:
        print("\n8. 200-image batch (200 x 2.7 MB photos)")
        import psutil
        # Short path: 200 long paths would exceed Windows' 32K command-line limit.
        src = tmp / "p.jpg"
        shutil.copy(FIX / "16_photo_like.jpg", src)
        for q in ["original", "medium"]:
            p = psutil.Popen([str(TARGET), "--quality", q, "--out", str(tmp / "batch.pdf"), *[str(src)] * 200], stdout=subprocess.PIPE)
            peak = 0
            while p.poll() is None:
                try:
                    peak = max(peak, p.memory_info().peak_wset)
                except psutil.Error:
                    pass
                time.sleep(0.05)
            res = json.loads(p.stdout.read())
            print(f"  {q:9} {res['ms']/1000:6.1f} s  output {res['bytes']/1e6:6.0f} MB  peak memory {peak/1e6:5.0f} MB")
            check(f"{q}: memory stays bounded", peak < 400e6, f"{peak/1e6:.0f} MB")

    shutil.rmtree(tmp, ignore_errors=True)
    print(f"\n{sum(results)}/{len(results)} checks passed")
    sys.exit(0 if all(results) else 1)


if __name__ == "__main__":
    main()
