//! Minimal streaming PDF writer for image pages.
//!
//! Each object is written straight to disk as soon as it is ready, so memory use
//! stays at roughly one image at a time no matter how many pages there are.

use std::collections::HashMap;
use std::io::{self, Write};

use flate2::{write::ZlibEncoder, Compression};

use crate::images::{ColorSpace, Filter, PreparedImage};

/// A4 in PDF points (1 pt = 1/72 inch).
pub const A4_W: f64 = 595.2756;
pub const A4_H: f64 = 841.8898;

struct Counting<W: Write> {
    inner: W,
    pos: u64,
}

impl<W: Write> Write for Counting<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.pos += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

pub struct PdfWriter<W: Write> {
    w: Counting<W>,
    offsets: Vec<u64>, // index = object id - 1; 0 = not yet written
    pages: Vec<u32>,
    /// ICC profiles already written, so pages that share one reuse it.
    icc_ids: HashMap<Vec<u8>, u32>,
}

const CATALOG: u32 = 1;
const PAGES: u32 = 2;

impl<W: Write> PdfWriter<W> {
    pub fn new(inner: W) -> io::Result<Self> {
        let mut w = Counting { inner, pos: 0 };
        // Binary comment marks the file as binary for transfer tools.
        w.write_all(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n")?;
        Ok(Self { w, offsets: vec![0, 0], pages: Vec::new(), icc_ids: HashMap::new() })
    }

    fn alloc(&mut self) -> u32 {
        self.offsets.push(0);
        self.offsets.len() as u32
    }

    fn begin(&mut self, id: u32) -> io::Result<()> {
        self.offsets[id as usize - 1] = self.w.pos;
        write!(self.w, "{id} 0 obj\n")
    }

    fn stream(&mut self, id: u32, dict: &str, data: &[u8]) -> io::Result<()> {
        self.begin(id)?;
        write!(self.w, "<< {dict} /Length {} >>\nstream\n", data.len())?;
        self.w.write_all(data)?;
        self.w.write_all(b"\nendstream\nendobj\n")
    }

    /// Adds one page of `page_w` x `page_h` points with the image placed by `matrix`
    /// (the `cm` operands that map the image's unit square onto the page).
    pub fn add_image_page(
        &mut self,
        img: &PreparedImage,
        page_w: f64,
        page_h: f64,
        matrix: [f64; 6],
    ) -> io::Result<()> {
        let smask_id = match &img.smask {
            Some(mask) => {
                let id = self.alloc();
                let dict = format!(
                    "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode {}",
                    img.width,
                    img.height,
                    predictor_parms(1, img.width)
                );
                self.stream(id, &dict, mask)?;
                Some(id)
            }
            None => None,
        };

        let (device, colors) = match img.color {
            ColorSpace::Gray => ("/DeviceGray", 1),
            ColorSpace::Rgb => ("/DeviceRGB", 3),
            ColorSpace::Cmyk => ("/DeviceCMYK", 4),
        };
        let cs = match &img.icc {
            Some(profile) => format!("[/ICCBased {} 0 R]", self.icc_profile(profile, colors, device)?),
            None => device.to_string(),
        };

        let image_id = self.alloc();
        let mut dict = format!(
            "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {cs} /BitsPerComponent 8",
            img.width, img.height
        );
        match img.filter {
            Filter::Dct => dict.push_str(" /Filter /DCTDecode"),
            Filter::FlatePredicted => {
                dict.push_str(" /Filter /FlateDecode ");
                dict.push_str(&predictor_parms(colors, img.width));
            }
        }
        if img.invert_cmyk {
            // Adobe-style CMYK JPEGs store inverted values.
            dict.push_str(" /Decode [1 0 1 0 1 0 1 0]");
        }
        if let Some(id) = smask_id {
            dict.push_str(&format!(" /SMask {id} 0 R"));
        }
        self.stream(image_id, &dict, &img.data)?;

        let content_id = self.alloc();
        let [a, b, c, d, e, f] = matrix.map(num);
        let content = format!("q {a} {b} {c} {d} {e} {f} cm /Im0 Do Q");
        self.stream(content_id, "", content.as_bytes())?;

        let page_id = self.alloc();
        self.begin(page_id)?;
        write!(
            self.w,
            "<< /Type /Page /Parent {PAGES} 0 R /MediaBox [0 0 {} {}] /Resources << /XObject << /Im0 {image_id} 0 R >> >> /Contents {content_id} 0 R >>\nendobj\n",
            num(page_w),
            num(page_h)
        )?;
        self.pages.push(page_id);
        Ok(())
    }

    /// Writes an ICC profile stream the first time it is seen; returns its object id.
    fn icc_profile(&mut self, profile: &[u8], components: u32, alternate: &str) -> io::Result<u32> {
        if let Some(&id) = self.icc_ids.get(profile) {
            return Ok(id);
        }
        let id = self.alloc();
        let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
        z.write_all(profile)?;
        let data = z.finish()?;
        self.stream(id, &format!("/N {components} /Alternate {alternate} /Filter /FlateDecode"), &data)?;
        self.icc_ids.insert(profile.to_vec(), id);
        Ok(id)
    }

    pub fn finish(mut self) -> io::Result<W> {
        self.begin(CATALOG)?;
        write!(self.w, "<< /Type /Catalog /Pages {PAGES} 0 R >>\nendobj\n")?;

        self.begin(PAGES)?;
        let kids: Vec<String> = self.pages.iter().map(|id| format!("{id} 0 R")).collect();
        write!(
            self.w,
            "<< /Type /Pages /Kids [{}] /Count {} >>\nendobj\n",
            kids.join(" "),
            self.pages.len()
        )?;

        let info = self.alloc();
        self.begin(info)?;
        write!(self.w, "<< /Producer (Folia) >>\nendobj\n")?;

        let xref_pos = self.w.pos;
        let count = self.offsets.len() + 1;
        write!(self.w, "xref\n0 {count}\n0000000000 65535 f \n")?;
        for off in &self.offsets {
            write!(self.w, "{off:010} 00000 n \n")?;
        }
        write!(
            self.w,
            "trailer\n<< /Size {count} /Root {CATALOG} 0 R /Info {info} 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n"
        )?;
        self.w.flush()?;
        Ok(self.w.inner)
    }
}

fn predictor_parms(colors: u32, width: u32) -> String {
    format!("/DecodeParms << /Predictor 15 /Colors {colors} /BitsPerComponent 8 /Columns {width} >>")
}

/// Compact number formatting for PDF operands.
fn num(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// Unit-square transform (a, b, c, d, e, f) for each EXIF orientation, mapping
/// stored image coordinates (u, v) to upright display coordinates (s, t).
fn orientation_transform(o: u8) -> [f64; 6] {
    match o {
        2 => [-1.0, 0.0, 0.0, 1.0, 1.0, 0.0],
        3 => [-1.0, 0.0, 0.0, -1.0, 1.0, 1.0],
        4 => [1.0, 0.0, 0.0, -1.0, 0.0, 1.0],
        5 => [0.0, -1.0, -1.0, 0.0, 1.0, 1.0],
        6 => [0.0, -1.0, 1.0, 0.0, 0.0, 1.0],
        7 => [0.0, 1.0, 1.0, 0.0, 0.0, 0.0],
        8 => [0.0, 1.0, -1.0, 0.0, 1.0, 0.0],
        _ => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PageOrientation {
    Auto,
    Portrait,
    Landscape,
}

/// Lays an image out on an A4 page: picks the page orientation, then scales the
/// image to fit inside the margins, centred. Returns (page_w, page_h, cm matrix).
pub fn layout(img: &PreparedImage, orient: PageOrientation, margin_pt: f64) -> (f64, f64, [f64; 6]) {
    let (dw, dh) = img.display_size();
    let landscape = match orient {
        PageOrientation::Auto => dw > dh,
        PageOrientation::Portrait => false,
        PageOrientation::Landscape => true,
    };
    let (pw, ph) = if landscape { (A4_H, A4_W) } else { (A4_W, A4_H) };
    let aw = (pw - 2.0 * margin_pt).max(1.0);
    let ah = (ph - 2.0 * margin_pt).max(1.0);
    let scale = (aw / dw as f64).min(ah / dh as f64);
    let w = dw as f64 * scale;
    let h = dh as f64 * scale;
    let x = (pw - w) / 2.0;
    let y = (ph - h) / 2.0;
    let [a, b, c, d, e, f] = orientation_transform(img.orientation);
    (pw, ph, [w * a, h * b, w * c, h * d, x + w * e, y + h * f])
}
