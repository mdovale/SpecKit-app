//! Draw one JSON layout and a directory of little-endian `.f64` arrays.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

use spike_format::Arrays;
use spike_format::layout::FigureLayout;
use spike_render::{render, to_pdf, to_png, to_svg};

fn main() {
    let mut args = env::args().skip(1);
    let layout_path = args.next().unwrap_or_else(|| usage());
    let arrays_dir = args.next().unwrap_or_else(|| usage());
    let font_path = args.next().unwrap_or_else(|| usage());
    let out_dir = args.next().unwrap_or_else(|| usage());
    let scale = match args.next() {
        Some(text) => text.parse::<f64>().unwrap_or_else(|_| usage()),
        None => 4.0,
    };
    if args.next().is_some() {
        usage();
    }

    if let Err(err) = run(
        Path::new(&layout_path),
        Path::new(&arrays_dir),
        Path::new(&font_path),
        Path::new(&out_dir),
        scale,
    ) {
        eprintln!("{err}");
        process::exit(1);
    }
}

fn usage() -> ! {
    eprintln!("usage: render_figure <layout.json> <arrays_dir> <font.ttf> <out_dir> [png_scale]");
    process::exit(2);
}

fn run(
    layout_path: &Path,
    arrays_dir: &Path,
    font_path: &Path,
    out_dir: &Path,
    scale: f64,
) -> Result<(), String> {
    let layout_text = fs::read_to_string(layout_path).map_err(|err| err.to_string())?;
    let layout: FigureLayout = serde_json::from_str(&layout_text).map_err(|err| err.to_string())?;
    let arrays = read_arrays(arrays_dir)?;
    let font_bytes = fs::read(font_path).map_err(|err| err.to_string())?;
    let mut fonts = BTreeMap::new();
    for font in &layout.fonts {
        fonts.insert(font.id.clone(), font_bytes.clone());
    }
    let metadata = vec![
        ("Title".to_string(), "spike-render example".to_string()),
        ("engine".to_string(), "caller-supplied arrays".to_string()),
    ];
    let page = render(&layout, &arrays, &fonts, &metadata).map_err(|err| err.to_string())?;
    fs::create_dir_all(out_dir).map_err(|err| err.to_string())?;
    fs::write(
        out_dir.join("figure.png"),
        to_png(&page, scale).map_err(|e| e.to_string())?,
    )
    .map_err(|err| err.to_string())?;
    fs::write(
        out_dir.join("figure.svg"),
        to_svg(&page).map_err(|e| e.to_string())?,
    )
    .map_err(|err| err.to_string())?;
    fs::write(
        out_dir.join("figure.pdf"),
        to_pdf(&page).map_err(|e| e.to_string())?,
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

fn read_arrays(dir: &Path) -> Result<Arrays, String> {
    let mut arrays = Arrays::new();
    let entries = fs::read_dir(dir).map_err(|err| err.to_string())?;
    for entry in entries {
        let entry = entry.map_err(|err| err.to_string())?;
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("f64") {
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or_else(|| format!("bad array file {}", path.display()))?
            .to_string();
        arrays.insert(name, read_f64_le(&path)?);
    }
    Ok(arrays)
}

fn read_f64_le(path: &PathBuf) -> Result<Vec<f64>, String> {
    let bytes = fs::read(path).map_err(|err| err.to_string())?;
    if bytes.len() % 8 != 0 {
        return Err(format!("{} length is not a multiple of 8", path.display()));
    }
    let mut values = Vec::with_capacity(bytes.len() / 8);
    for chunk in bytes.as_chunks::<8>().0 {
        values.push(f64::from_le_bytes(*chunk));
    }
    Ok(values)
}
