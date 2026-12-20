# Folia

A small desktop app for Windows and macOS that turns images into A4 PDFs. It works offline and never uploads anything.

![Folia with six images loaded: two document scans and a receipt on portrait pages, a lake photo and a whiteboard on landscape pages, and the save settings on the right](docs/screenshot.png)

Drop in JPEG, PNG, WebP, TIFF, BMP or GIF files (or pick them), drag the pages into order, and save either one PDF or a separate PDF per image. Each image becomes one A4 page, portrait or landscape, with an optional 10 or 20 mm margin.

There are four quality settings:

| Setting | What happens |
|---|---|
| Original | JPEGs are copied into the PDF byte for byte, so there is no quality loss. Other formats are stored losslessly. |
| High | Re-compressed as JPEG at full resolution. |
| Print | JPEG, capped at 300 dpi for an A4 page. |
| Email | Smallest files, capped at 150 dpi. |

A re-compressed JPEG is never allowed to end up bigger than the original; if it would, the original is used instead. Phone photos taken sideways come out the right way up, transparent PNGs keep their transparency, and CMYK JPEGs print correctly. Photos with a color profile, such as iPhone pictures in Display P3, keep it, so their colors look the same in the PDF as in the photo. HEIC and AVIF photos aren't supported yet, and the app tells you so.

## Download

Installers are on the [latest release](https://github.com/ryanthony6/folia-image-to-pdf/releases/latest) page.

**Windows 10 and 11:** download `Folia_x.y.z_x64-setup.exe` and run it. The installer isn't code-signed yet, so SmartScreen may show "Windows protected your PC" the first time. Click More info, then Run anyway.

**macOS 10.15 or later** (Apple Silicon and Intel): download `Folia_x.y.z_universal.dmg`, open it and drag Folia into Applications. The app isn't signed with an Apple Developer ID yet, so the first time you open it macOS will refuse. Close the message, go to System Settings > Privacy & Security, scroll down and click Open Anyway next to Folia. If macOS instead says the app "is damaged", run this once in Terminal:

```bash
xattr -cr /Applications/Folia.app
```

## Building

You need Rust (via rustup) and Bun. On Windows you also need the Visual Studio C++ Build Tools; on macOS, the Xcode Command Line Tools (`xcode-select --install`).

```powershell
bun install
bun run tauri dev      # run the app while developing
bun run tauri build    # make the installer in src-tauri\target\release\bundle\nsis\
```

To work on the UI alone, run `bun run dev` and open http://localhost:1420/preview.html. That page loads the real interface with a fake backend, so it works in any browser.

## Testing

`scripts/verify.py` converts a set of awkward test images and checks the results with tools that have nothing to do with Folia: qpdf (through pikepdf) for PDF structure, MuPDF to render each page and compare it with the source image, SHA-256 to confirm JPEGs weren't touched, LittleCMS (through Pillow) as the reference for color profile conversion, and img2pdf as a size reference. It also checks that damaged files, oversized "image bombs" and bad output paths are rejected.

```powershell
pip install pillow pillow-heif numpy pikepdf pymupdf img2pdf psutil
python scripts/make_fixtures.py
cargo build --release --example convert --manifest-path src-tauri/Cargo.toml
python scripts/verify.py
```

Add `--quick` to skip the 200-image batch test.

## Where things are

The Rust side is in `src-tauri/src`. `images.rs` reads images and handles JPEG passthrough, rotation and compression, `pdf.rs` writes the PDF and lays out each page, and `convert.rs` runs a whole conversion with progress and cancel. The React UI is in `src`, and `src/lib/api.ts` has every call into Rust.
