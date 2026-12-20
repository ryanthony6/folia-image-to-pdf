//! Command-line driver for the conversion engine, used by scripts/verify.py.
//!
//! cargo run --release --example convert -- [--quality original|high|medium|low]
//!     [--margin MM] [--orientation auto|portrait|landscape]
//!     (--out FILE.pdf | --dir FOLDER) IMAGE...

use std::sync::atomic::AtomicBool;
use std::time::Instant;

use folia_lib::convert::{convert, ConvertOptions, Output};

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut quality, mut margin, mut orientation) = ("original".to_string(), 0.0, "auto".to_string());
    let mut output = None;
    let mut inputs = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--quality" => quality = args.next().unwrap(),
            "--margin" => margin = args.next().unwrap().parse().unwrap(),
            "--orientation" => orientation = args.next().unwrap(),
            "--out" => output = Some(Output::Single { path: args.next().unwrap() }),
            "--dir" => output = Some(Output::PerImage { dir: args.next().unwrap() }),
            _ => inputs.push(a),
        }
    }
    let opts: ConvertOptions = serde_json::from_value(serde_json::json!({
        "orientation": orientation, "marginMm": margin, "quality": quality
    }))
    .expect("bad options");
    let start = Instant::now();
    match convert(&inputs, &output.expect("--out or --dir"), &opts, &AtomicBool::new(false), |_| {}) {
        Ok(r) => println!(
            "{}",
            serde_json::json!({ "files": r.files, "bytes": r.bytes, "ms": start.elapsed().as_millis() })
        ),
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}
