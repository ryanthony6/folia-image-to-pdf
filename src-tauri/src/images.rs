//! Reading images and preparing them for embedding in a PDF.
//!
//! JPEGs are embedded byte-for-byte (no re-encoding) and their EXIF rotation is
//! applied by the page transform instead of by touching pixels. Other formats are
//! decoded and stored losslessly (Flate + PNG predictors), with transparency kept
//! as a soft mask. The lossy quality levels re-encode as JPEG and cap resolution.

use std::io::{Cursor, Write};
use std::path::Path;

use base64::Engine as _;
use flate2::{write::ZlibEncoder, Compression};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ExtendedColorType, GenericImageView, ImageDecoder, ImageReader, Limits};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorSpace {
    Gray,
    Rgb,
    Cmyk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// JPEG data, embedded as-is.
    Dct,
    /// zlib-compressed rows, each prefixed with a PNG filter type byte.
    FlatePredicted,
}

pub struct PreparedImage {
    pub width: u32,
    pub height: u32,
    pub color: ColorSpace,
    pub filter: Filter,
    pub data: Vec<u8>,
    pub invert_cmyk: bool,
    /// Flate-compressed (predicted) 8-bit alpha channel.
    pub smask: Option<Vec<u8>>,
    /// EXIF orientation (1-8) still to be applied when placing on the page.
    pub orientation: u8,
    /// Embedded ICC colour profile (e.g. Display P3), already checked to match `color`.
    pub icc: Option<Vec<u8>>,
}

impl PreparedImage {
    /// Size as it should appear upright.
    pub fn display_size(&self) -> (u32, u32) {
        if (5..=8).contains(&self.orientation) {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    /// Lossless: JPEGs untouched, everything else Flate-compressed.
    Original,
    /// JPEG q90, full resolution.
    High,
    /// JPEG q75, capped at A4 @ 300 dpi (3508 px long edge).
    Medium,
    /// JPEG q60 with half-resolution colour, capped at A4 @ 150 dpi (1754 px long edge).
    Low,
}

impl Quality {
    fn jpeg_quality(self) -> Option<u8> {
        match self {
            Quality::Original => None,
            Quality::High => Some(90),
            Quality::Medium => Some(75),
            Quality::Low => Some(60),
        }
    }
    fn max_edge(self) -> Option<u32> {
        match self {
            Quality::Medium => Some(3508),
            Quality::Low => Some(1754),
            _ => None,
        }
    }
}

// ---------- JPEG header parsing ----------

struct JpegInfo {
    width: u32,
    height: u32,
    components: u8,
    precision: u8,
    huffman: bool,
    adobe: bool,
    icc: Option<Vec<u8>>,
}

/// Joins the ICC profile chunks stored in APP2 "ICC_PROFILE" segments
/// (sequence number, total count, data). Missing or duplicate chunks: no profile.
fn join_icc_chunks(mut chunks: Vec<(u8, u8, &[u8])>) -> Option<Vec<u8>> {
    let count = chunks.first()?.1 as usize;
    chunks.sort_by_key(|c| c.0);
    let complete = chunks.len() == count
        && chunks.iter().enumerate().all(|(k, c)| c.0 as usize == k + 1 && c.1 as usize == count);
    complete.then(|| chunks.iter().flat_map(|c| c.2.iter().copied()).collect())
}

fn parse_jpeg(data: &[u8]) -> Option<JpegInfo> {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return None;
    }
    let mut i = 2;
    let mut adobe = false;
    let mut icc_chunks = Vec::new();
    while i + 4 <= data.len() {
        if data[i] != 0xFF {
            return None;
        }
        let m = data[i + 1];
        if m == 0xFF {
            i += 1; // fill byte
            continue;
        }
        if m == 0x01 || (0xD0..=0xD8).contains(&m) {
            i += 2; // markers without a length
            continue;
        }
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        if len < 2 || i + 2 + len > data.len() {
            return None;
        }
        let seg = &data[i + 4..i + 2 + len];
        match m {
            0xEE if seg.starts_with(b"Adobe") => adobe = true,
            0xE2 if seg.len() > 14 && seg.starts_with(b"ICC_PROFILE\0") => {
                icc_chunks.push((seg[12], seg[13], &seg[14..]));
            }
            0xC0..=0xCF if !matches!(m, 0xC4 | 0xC8 | 0xCC) => {
                if seg.len() < 6 {
                    return None;
                }
                return Some(JpegInfo {
                    precision: seg[0],
                    height: u16::from_be_bytes([seg[1], seg[2]]) as u32,
                    width: u16::from_be_bytes([seg[3], seg[4]]) as u32,
                    components: seg[5],
                    huffman: matches!(m, 0xC0 | 0xC1 | 0xC2),
                    adobe,
                    icc: join_icc_chunks(icc_chunks),
                });
            }
            0xDA => return None, // scan data before any frame header
            _ => {}
        }
        i += 2 + len;
    }
    None
}

impl JpegInfo {
    /// Whether PDF readers can display this JPEG via DCTDecode as-is.
    fn embeddable(&self) -> bool {
        self.precision == 8
            && self.huffman
            && matches!(self.components, 1 | 3 | 4)
            && self.width > 0
            && self.height > 0
    }
}

fn exif_orientation(data: &[u8]) -> u8 {
    exif::Reader::new()
        .read_from_container(&mut Cursor::new(data))
        .ok()
        .and_then(|e| {
            e.get_field(exif::Tag::Orientation, exif::In::PRIMARY)
                .and_then(|f| f.value.get_uint(0))
        })
        .filter(|o| (1..=8).contains(o))
        .unwrap_or(1) as u8
}

/// Returns `icc` only if it looks like a usable ICC profile for images in
/// `color`. A bad profile is dropped (the image then behaves as untagged sRGB)
/// rather than risk a PDF that some readers refuse to open.
fn checked_icc(icc: Option<&[u8]>, color: ColorSpace) -> Option<Vec<u8>> {
    let p = icc?;
    let be32 = |at: usize| u32::from_be_bytes([p[at], p[at + 1], p[at + 2], p[at + 3]]) as usize;
    if p.len() < 132 || p.len() > 4 << 20 || be32(0) > p.len() || &p[36..40] != b"acsp" {
        return None;
    }
    let tags = be32(128);
    let expected = match color {
        ColorSpace::Gray => b"GRAY",
        ColorSpace::Rgb => b"RGB ",
        ColorSpace::Cmyk => b"CMYK",
    };
    let ok = &p[16..20] == expected
        && matches!(&p[12..16], b"mntr" | b"scnr" | b"prtr" | b"spac")
        && tags > 0
        && 132 + tags * 12 <= p.len();
    ok.then(|| p[..be32(0)].to_vec())
}

fn is_heif(data: &[u8]) -> bool {
    data.len() >= 12
        && &data[4..8] == b"ftyp"
        && matches!(&data[8..12], b"heic" | b"heix" | b"hevc" | b"heim" | b"heis" | b"mif1" | b"msf1" | b"avif")
}

// ---------- decoding ----------

/// Decodes an image (EXIF rotation applied). Also returns the format name and
/// the embedded ICC profile, if any (not yet checked).
fn decode(data: &[u8]) -> Result<(DynamicImage, &'static str, Option<Vec<u8>>), String> {
    if is_heif(data) {
        return Err("HEIC/AVIF photos aren't supported yet. Export them as JPEG first.".into());
    }
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    // Enough for a ~100 MP scan, but a tiny file claiming huge dimensions is
    // rejected instead of eating all RAM (up to 6 images decode at once).
    let mut limits = Limits::default();
    limits.max_alloc = Some(1 << 30);
    limits.max_image_width = Some(30_000);
    limits.max_image_height = Some(30_000);
    reader.limits(limits);
    let format = reader
        .format()
        .ok_or_else(|| "Not a supported image format.".to_string())?;
    let mut decoder = reader.into_decoder().map_err(friendly)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let icc = decoder.icc_profile().ok().flatten();
    let mut img = DynamicImage::from_decoder(decoder).map_err(friendly)?;
    img.apply_orientation(orientation);
    Ok((img, format_name(format), icc))
}

fn friendly(e: image::ImageError) -> String {
    match e {
        image::ImageError::Unsupported(_) => "This image uses a feature that isn't supported.".into(),
        image::ImageError::Limits(_) => "This image is too large to process.".into(),
        _ => "The file is damaged or not a valid image.".into(),
    }
}

fn format_name(f: image::ImageFormat) -> &'static str {
    use image::ImageFormat::*;
    match f {
        Jpeg => "JPEG",
        Png => "PNG",
        WebP => "WebP",
        Bmp => "BMP",
        Tiff => "TIFF",
        Gif => "GIF",
        _ => "Image",
    }
}

// ---------- encoding ----------

/// PNG-style per-row filtering (adaptive, minimum sum of absolute differences)
/// followed by zlib, matching PDF's `/Predictor 15`.
fn flate_predicted(raw: &[u8], width: u32, bpp: usize) -> Vec<u8> {
    let stride = width as usize * bpp;
    let mut enc = ZlibEncoder::new(Vec::with_capacity(raw.len() / 3), Compression::default());
    let zero = vec![0u8; stride];
    let mut cands: [Vec<u8>; 5] = std::array::from_fn(|_| vec![0u8; stride]);
    for (r, row) in raw.chunks_exact(stride).enumerate() {
        let prev = if r == 0 { &zero[..] } else { &raw[(r - 1) * stride..r * stride] };
        for i in 0..stride {
            let x = row[i];
            let a = if i >= bpp { row[i - bpp] } else { 0 };
            let b = prev[i];
            let c = if i >= bpp { prev[i - bpp] } else { 0 };
            cands[0][i] = x;
            cands[1][i] = x.wrapping_sub(a);
            cands[2][i] = x.wrapping_sub(b);
            cands[3][i] = x.wrapping_sub(((a as u16 + b as u16) / 2) as u8);
            cands[4][i] = x.wrapping_sub(paeth(a, b, c));
        }
        let best = (0..5)
            .min_by_key(|&k| cands[k].iter().map(|&v| (v as i8).unsigned_abs() as u64).sum::<u64>())
            .unwrap();
        enc.write_all(&[best as u8]).unwrap();
        enc.write_all(&cands[best]).unwrap();
    }
    enc.finish().unwrap()
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i16 + b as i16 - c as i16;
    let (pa, pb, pc) = ((p - a as i16).abs(), (p - b as i16).abs(), (p - c as i16).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn alpha_mask(img: &DynamicImage) -> Option<Vec<u8>> {
    if !img.color().has_alpha() {
        return None;
    }
    let alpha: Vec<u8> = img.to_rgba8().pixels().map(|p| p.0[3]).collect();
    if alpha.iter().all(|&v| v == 255) {
        return None;
    }
    Some(flate_predicted(&alpha, img.width(), 1))
}

fn encode_lossless(img: &DynamicImage, icc: Option<&[u8]>) -> PreparedImage {
    let (w, h) = img.dimensions();
    let smask = alpha_mask(img);
    let (color, raw, bpp) = if img.color().has_color() {
        (ColorSpace::Rgb, img.to_rgb8().into_raw(), 3)
    } else {
        (ColorSpace::Gray, img.to_luma8().into_raw(), 1)
    };
    PreparedImage {
        width: w,
        height: h,
        color,
        filter: Filter::FlatePredicted,
        data: flate_predicted(&raw, w, bpp),
        invert_cmyk: false,
        smask,
        orientation: 1,
        icc: checked_icc(icc, color),
    }
}

fn encode_lossy(img: DynamicImage, q: Quality, icc: Option<&[u8]>) -> Result<PreparedImage, String> {
    // Triangle is an antialiased (area-weighted) downscale: ~25% faster than CatmullRom.
    let img = match q.max_edge() {
        Some(max) if img.width().max(img.height()) > max => img.resize(max, max, FilterType::Triangle),
        _ => img,
    };
    let (w, h) = img.dimensions();
    let (w16, h16) = (
        u16::try_from(w).map_err(|_| "This image is too large to process.")?,
        u16::try_from(h).map_err(|_| "This image is too large to process.")?,
    );
    let smask = alpha_mask(&img);
    let mut data = Vec::new();
    // jpeg-encoder (SIMD) is ~3x faster than image's built-in encoder.
    let mut enc = jpeg_encoder::Encoder::new(&mut data, q.jpeg_quality().unwrap_or(90));
    if q != Quality::Low {
        // Full-resolution colour keeps coloured text sharp (measured +4.3 dB PSNR on a
        // document). Email mode keeps the default 4:2:0: 28% smaller, ~0.1 dB worse.
        enc.set_sampling_factor(jpeg_encoder::SamplingFactor::R_4_4_4);
    }
    let color = if img.color().has_color() {
        enc.encode(&img.to_rgb8(), w16, h16, jpeg_encoder::ColorType::Rgb)
            .map_err(|e| e.to_string())?;
        ColorSpace::Rgb
    } else {
        enc.encode(&img.to_luma8(), w16, h16, jpeg_encoder::ColorType::Luma)
            .map_err(|e| e.to_string())?;
        ColorSpace::Gray
    };
    Ok(PreparedImage {
        width: w,
        height: h,
        color,
        filter: Filter::Dct,
        data,
        invert_cmyk: false,
        smask,
        orientation: 1,
        icc: checked_icc(icc, color),
    })
}

/// Reads and prepares one image file for a PDF page.
pub fn prepare(path: &Path, quality: Quality) -> Result<PreparedImage, String> {
    let data = std::fs::read(path).map_err(|e| format!("Couldn't read the file: {e}"))?;

    if let Some(info) = parse_jpeg(&data).filter(JpegInfo::embeddable) {
        let color = match info.components {
            1 => ColorSpace::Gray,
            4 => ColorSpace::Cmyk,
            _ => ColorSpace::Rgb,
        };
        let passthrough = PreparedImage {
            width: info.width,
            height: info.height,
            color,
            filter: Filter::Dct,
            invert_cmyk: info.components == 4 && info.adobe,
            smask: None,
            orientation: exif_orientation(&data),
            icc: checked_icc(info.icc.as_deref(), color),
            data,
        };
        if quality == Quality::Original {
            return Ok(passthrough);
        }
        // Re-encode, but never make the file bigger than the original JPEG.
        // A CMYK profile is dropped here, since the re-encoded image is RGB.
        let (img, _, _) = decode(&passthrough.data)?;
        let smaller = encode_lossy(img, quality, info.icc.as_deref())?;
        return Ok(if smaller.data.len() < passthrough.data.len() { smaller } else { passthrough });
    }

    let (img, _, icc) = decode(&data)?;
    if quality == Quality::Original {
        Ok(encode_lossless(&img, icc.as_deref()))
    } else {
        encode_lossy(img, quality, icc.as_deref())
    }
}

// ---------- inspection (for the UI list) ----------

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ImageMeta {
    pub path: String,
    pub name: String,
    pub format: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    /// JPEG data URL, max 320 px, already upright.
    pub thumb: Option<String>,
    pub error: Option<String>,
}

const THUMB: u32 = 320;

fn thumb_url(img: &DynamicImage) -> Option<String> {
    let t = img.thumbnail(THUMB, THUMB).to_rgb8();
    let mut buf = Vec::new();
    JpegEncoder::new_with_quality(&mut buf, 80)
        .encode(&t, t.width(), t.height(), ExtendedColorType::Rgb8)
        .ok()?;
    Some(format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(buf)
    ))
}

/// Fast, downscaled JPEG decode using DCT scaling (big scans decode in a fraction
/// of the time). Also proves the compressed data is readable.
fn jpeg_preview(data: &[u8], adobe: bool) -> Result<DynamicImage, String> {
    let mut dec = jpeg_decoder::Decoder::new(Cursor::new(data));
    dec.scale(THUMB as u16, THUMB as u16)
        .map_err(|_| "The file is damaged or not a valid image.".to_string())?;
    let px = dec
        .decode()
        .map_err(|_| "The file is damaged or not a valid image.".to_string())?;
    let info = dec.info().ok_or("The file is damaged or not a valid image.")?;
    let (w, h) = (info.width as u32, info.height as u32);
    use jpeg_decoder::PixelFormat::*;
    let img = match info.pixel_format {
        L8 => DynamicImage::ImageLuma8(image::GrayImage::from_raw(w, h, px).ok_or("bad size")?),
        RGB24 => DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, px).ok_or("bad size")?),
        CMYK32 => {
            let rgb: Vec<u8> = px
                .chunks_exact(4)
                .flat_map(|p| {
                    // Adobe CMYK stores inverted values (255 = no ink).
                    let [c, m, y, k] = if adobe { [p[0], p[1], p[2], p[3]] } else { [255 - p[0], 255 - p[1], 255 - p[2], 255 - p[3]] };
                    [c, m, y].map(|v| (v as u16 * k as u16 / 255) as u8)
                })
                .collect();
            DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, rgb).ok_or("bad size")?)
        }
        L16 => return Err("This image uses a feature that isn't supported.".into()),
    };
    Ok(img)
}

pub fn inspect(path: &Path) -> ImageMeta {
    let mut meta = ImageMeta {
        path: path.to_string_lossy().into_owned(),
        name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        format: String::new(),
        width: 0,
        height: 0,
        bytes: 0,
        thumb: None,
        error: None,
    };
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(e) => {
            meta.error = Some(format!("Couldn't read the file: {e}"));
            return meta;
        }
    };
    meta.bytes = data.len() as u64;

    let result = if let Some(info) = parse_jpeg(&data).filter(JpegInfo::embeddable) {
        meta.format = "JPEG".into();
        let o = exif_orientation(&data);
        (meta.width, meta.height) = if (5..=8).contains(&o) { (info.height, info.width) } else { (info.width, info.height) };
        jpeg_preview(&data, info.adobe).map(|mut img| {
            img.apply_orientation(Orientation::from_exif(o).unwrap_or(Orientation::NoTransforms));
            img
        })
    } else {
        decode(&data).map(|(img, fmt, _)| {
            meta.format = fmt.into();
            (meta.width, meta.height) = img.dimensions();
            img
        })
    };
    match result {
        Ok(img) => meta.thumb = thumb_url(&img),
        Err(e) => meta.error = Some(e),
    }
    meta
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Smallest header `checked_icc` accepts: 132 bytes, one tag.
    fn fake_profile(class: &[u8; 4], space: &[u8; 4]) -> Vec<u8> {
        let mut p = vec![0u8; 144];
        p[0..4].copy_from_slice(&144u32.to_be_bytes());
        p[12..16].copy_from_slice(class);
        p[16..20].copy_from_slice(space);
        p[36..40].copy_from_slice(b"acsp");
        p[128..132].copy_from_slice(&1u32.to_be_bytes());
        p
    }

    #[test]
    fn icc_profiles_are_checked_against_the_image() {
        let rgb = fake_profile(b"mntr", b"RGB ");
        assert!(checked_icc(Some(&rgb), ColorSpace::Rgb).is_some());
        assert!(checked_icc(Some(&rgb), ColorSpace::Gray).is_none(), "wrong channel count");
        assert!(checked_icc(Some(&rgb[..100]), ColorSpace::Rgb).is_none(), "truncated");
        assert!(checked_icc(Some(b"not a profile at all"), ColorSpace::Rgb).is_none());
        let mut no_sig = rgb.clone();
        no_sig[36..40].copy_from_slice(b"xxxx");
        assert!(checked_icc(Some(&no_sig), ColorSpace::Rgb).is_none(), "missing acsp signature");
        let mut too_many_tags = rgb.clone();
        too_many_tags[128..132].copy_from_slice(&1000u32.to_be_bytes());
        assert!(checked_icc(Some(&too_many_tags), ColorSpace::Rgb).is_none());
        assert!(checked_icc(Some(&fake_profile(b"link", b"RGB ")), ColorSpace::Rgb).is_none(), "device link");
    }

    #[test]
    fn jpeg_icc_chunks_are_joined_in_order() {
        assert_eq!(join_icc_chunks(vec![(2, 2, b"cd"), (1, 2, b"ab")]), Some(b"abcd".to_vec()));
        assert_eq!(join_icc_chunks(vec![(1, 2, b"ab")]), None, "missing chunk");
        assert_eq!(join_icc_chunks(vec![(1, 2, b"ab"), (1, 2, b"ab")]), None, "duplicate chunk");
        assert_eq!(join_icc_chunks(vec![]), None);
    }

    #[test]
    fn predictor_roundtrip_matches_png_semantics() {
        // Decode our own predicted stream and check it reproduces the input.
        let (w, bpp) = (7u32, 3usize);
        let raw: Vec<u8> = (0..(w as usize * bpp * 5)).map(|i| (i * 37 % 251) as u8).collect();
        let packed = flate_predicted(&raw, w, bpp);
        let mut un = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(&packed[..]), &mut un).unwrap();
        let stride = w as usize * bpp;
        let mut out = vec![0u8; raw.len()];
        for r in 0..5 {
            let f = un[r * (stride + 1)];
            let line = &un[r * (stride + 1) + 1..(r + 1) * (stride + 1)];
            for i in 0..stride {
                let a = if i >= bpp { out[r * stride + i - bpp] } else { 0 };
                let b = if r > 0 { out[(r - 1) * stride + i] } else { 0 };
                let c = if r > 0 && i >= bpp { out[(r - 1) * stride + i - bpp] } else { 0 };
                let pred = match f {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => ((a as u16 + b as u16) / 2) as u8,
                    _ => paeth(a, b, c),
                };
                out[r * stride + i] = line[i].wrapping_add(pred);
            }
        }
        assert_eq!(out, raw);
    }
}
