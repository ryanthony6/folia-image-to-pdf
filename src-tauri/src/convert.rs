//! Turning a list of image files into one PDF, or one PDF per image.

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::images::{prepare, Quality};
use crate::pdf::{layout, PageOrientation, PdfWriter};

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ConvertOptions {
    pub orientation: PageOrientation,
    pub margin_mm: f64,
    pub quality: Quality,
}

#[derive(Deserialize, Debug)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum Output {
    /// All images as pages of one PDF.
    Single { path: String },
    /// One PDF per image, named after the image, in this folder.
    PerImage { dir: String },
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ConvertResult {
    pub files: Vec<String>,
    pub bytes: u64,
}

pub const CANCELLED: &str = "Cancelled";

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Images prepared at once. Capped because each decoded photo can take
/// hundreds of MB (a 100 MP scan is ~300 MB as RGB).
fn parallelism() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get()).min(6)
}

/// Writes `inputs` as pages of a PDF at `out`. The file only appears once it is
/// complete; on error or cancel nothing is left behind.
fn write_pdf(
    inputs: &[PathBuf],
    out: &Path,
    opts: &ConvertOptions,
    cancel: &AtomicBool,
    mut on_page: impl FnMut(),
) -> Result<u64, String> {
    let tmp = out.with_extension("pdf.part");
    let margin_pt = opts.margin_mm.clamp(0.0, 50.0) * 72.0 / 25.4;
    let result = (|| -> Result<(), String> {
        let file = File::create(&tmp).map_err(|e| format!("Couldn't create the PDF: {e}"))?;
        let mut pdf = PdfWriter::new(BufWriter::with_capacity(1 << 20, file)).map_err(|e| e.to_string())?;
        // Prepare a group of images in parallel, then write them in order. Only one
        // group is in memory at a time, so long batches stay bounded.
        for group in inputs.chunks(parallelism()) {
            if cancel.load(Ordering::Relaxed) {
                return Err(CANCELLED.into());
            }
            let prepared: Vec<_> = std::thread::scope(|s| {
                let jobs: Vec<_> = group
                    .iter()
                    .map(|path| {
                        s.spawn(move || prepare(path, opts.quality).map_err(|e| format!("{}: {e}", file_name(path))))
                    })
                    .collect();
                jobs.into_iter()
                    .map(|j| j.join().unwrap_or_else(|_| Err("Unexpected error while reading an image.".into())))
                    .collect()
            });
            for img in prepared {
                let img = img?;
                let (pw, ph, m) = layout(&img, opts.orientation, margin_pt);
                pdf.add_image_page(&img, pw, ph, m).map_err(|e| e.to_string())?;
                on_page();
            }
        }
        let file = pdf.finish().map_err(|e| e.to_string())?;
        file.into_inner().map_err(|e| e.to_string())?.sync_all().map_err(|e| e.to_string())
    })();
    match result {
        Ok(()) => {
            fs::rename(&tmp, out).map_err(|e| format!("Couldn't save the PDF: {e}"))?;
            Ok(fs::metadata(out).map(|m| m.len()).unwrap_or(0))
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// `dir/stem.pdf`, or `dir/stem (2).pdf` etc. if taken (on disk or earlier in this run).
fn unique_pdf_path(dir: &Path, stem: &str, taken: &[String]) -> PathBuf {
    let mut n = 1;
    loop {
        let name = if n == 1 { format!("{stem}.pdf") } else { format!("{stem} ({n}).pdf") };
        let p = dir.join(&name);
        if !p.exists() && !taken.iter().any(|t| Path::new(t) == p) {
            return p;
        }
        n += 1;
    }
}

pub fn convert(
    inputs: &[String],
    output: &Output,
    opts: &ConvertOptions,
    cancel: &AtomicBool,
    progress: impl Fn(Progress),
) -> Result<ConvertResult, String> {
    let inputs: Vec<PathBuf> = inputs.iter().map(PathBuf::from).collect();
    if inputs.is_empty() {
        return Err("Add at least one image.".into());
    }
    // Only write where the save/folder dialogs could have pointed: a .pdf file, or
    // an existing folder. Stops a misbehaving frontend from overwriting other files.
    match output {
        Output::Single { path } if !path.to_ascii_lowercase().ends_with(".pdf") => {
            return Err("The output file must end in .pdf.".into());
        }
        Output::PerImage { dir } if !Path::new(dir).is_dir() => {
            return Err("The output folder doesn't exist.".into());
        }
        _ => {}
    }
    let total = inputs.len();
    let mut done = 0;
    progress(Progress { done, total });
    let mut step = || {
        done += 1;
        progress(Progress { done, total });
    };

    match output {
        Output::Single { path } => {
            let bytes = write_pdf(&inputs, Path::new(path), opts, cancel, &mut step)?;
            Ok(ConvertResult { files: vec![path.clone()], bytes })
        }
        Output::PerImage { dir } => {
            let dir = Path::new(dir);
            let mut files = Vec::new();
            let mut bytes = 0;
            for input in &inputs {
                let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "image".into());
                let out = unique_pdf_path(dir, &stem, &files);
                bytes += write_pdf(std::slice::from_ref(input), &out, opts, cancel, &mut step)?;
                files.push(out.to_string_lossy().into_owned());
            }
            Ok(ConvertResult { files, bytes })
        }
    }
}
