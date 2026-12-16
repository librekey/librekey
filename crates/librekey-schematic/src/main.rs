//! CLI: `librekey-schematic render [--out-dir DIR] [--no-png] <file.kdl>...`
//! or `librekey-schematic check <file.kdl>...`.

use librekey_schematic::render;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const HELP: &str = "\
librekey-schematic — KDL schematic text definitions -> SVG / PNG

USAGE:
    librekey-schematic render [--out-dir DIR] [--no-png] <file.kdl>...
    librekey-schematic check <file.kdl>...

OPTIONS:
    --out-dir DIR   write <stem>.svg / <stem>.png here (default: input dir)
    --no-png        only emit SVG (skip headless Chrome rasterization)
    -h, --help      show this help

PNG rendering uses $CHROME if set, otherwise a local Chrome/Chromium binary.";

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        println!("{HELP}");
        return;
    }
    let mut mode = args[0].as_str();
    let mut rest = &args[1..];
    if mode != "render" && mode != "check" {
        // Allow `librekey-schematic file.kdl` as shorthand for render.
        rest = &args[..];
        mode = "render";
    }
    let mut out_dir: Option<PathBuf> = None;
    let mut no_png = false;
    let mut files: Vec<PathBuf> = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--out-dir" => {
                i += 1;
                if i >= rest.len() {
                    eprintln!("error: --out-dir requires a directory");
                    std::process::exit(2);
                }
                out_dir = Some(PathBuf::from(&rest[i]));
            }
            "--no-png" => no_png = true,
            "-h" | "--help" => {
                println!("{HELP}");
                return;
            }
            other if other.starts_with("--") => {
                eprintln!("error: unknown option {other}");
                std::process::exit(2);
            }
            other => files.push(PathBuf::from(other)),
        }
        i += 1;
    }
    if files.is_empty() {
        eprintln!("error: no input .kdl files\n\n{HELP}");
        std::process::exit(2);
    }
    if mode == "check" {
        let mut fail = false;
        for f in &files {
            match check_file(f) {
                Ok((w, h)) => println!("ok   {} ({w} x {h})", f.display()),
                Err(e) => {
                    fail = true;
                    eprintln!("FAIL {}: {e}", f.display());
                }
            }
        }
        if fail {
            std::process::exit(1);
        }
        return;
    }

    let chrome = if no_png { None } else { find_chrome() };
    if !no_png && chrome.is_none() {
        eprintln!("note: no Chrome/Chromium found; writing SVG only (set CHROME=/path/to/chrome to enable PNG)");
    }
    let mut fail = false;
    for f in &files {
        match render_file(f, out_dir.as_deref(), chrome.as_deref()) {
            Ok(()) => {}
            Err(e) => {
                fail = true;
                eprintln!("FAIL {}: {e}", f.display());
            }
        }
    }
    if fail {
        std::process::exit(1);
    }
}

fn check_file(path: &Path) -> Result<(u32, u32), String> {
    let src = fs::read_to_string(path).map_err(|e| format!("cannot read: {e}"))?;
    let r = render(&src).map_err(|e| e.to_string())?;
    Ok((r.width.round() as u32, r.height.round() as u32))
}

fn render_file(path: &Path, out_dir: Option<&Path>, chrome: Option<&Path>) -> Result<(), String> {
    let src = fs::read_to_string(path).map_err(|e| format!("cannot read: {e}"))?;
    let r = render(&src).map_err(|e| e.to_string())?;
    let stem = path.file_stem().and_then(|s| s.to_str()).ok_or("invalid file name")?;
    let dir = out_dir.map(Path::to_path_buf).unwrap_or_else(|| path.parent().unwrap_or_else(|| Path::new(".")).to_path_buf());
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let svg_path = dir.join(format!("{stem}.svg"));
    fs::write(&svg_path, &r.svg).map_err(|e| format!("cannot write {}: {e}", svg_path.display()))?;
    println!("svg  {} ({} B)", svg_path.display(), r.svg.len());

    if let Some(chrome) = chrome {
        let png_path = dir.join(format!("{stem}.png"));
        rasterize(chrome, &svg_path, &png_path, r.width, r.height)?;
        println!("png  {} ({} B)", png_path.display(), fs::metadata(&png_path).map(|m| m.len()).unwrap_or(0));
    }
    Ok(())
}

fn rasterize(chrome: &Path, svg: &Path, png: &Path, w: f64, h: f64) -> Result<(), String> {
    let svg_abs = fs::canonicalize(svg).map_err(|e| format!("cannot resolve {}: {e}", svg.display()))?;
    let png_abs = if png.is_absolute() {
        png.to_path_buf()
    } else {
        env::current_dir().map_err(|e| e.to_string())?.join(png)
    };
    if let Some(parent) = png_abs.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let url = format!(
        "file://{}",
        svg_abs.to_string_lossy().replace(' ', "%20").replace('#', "%23")
    );
    let size = format!("{},{}", w.round() as u32, h.round() as u32);
    let shot = format!("--screenshot={}", png_abs.display());
    let status = Command::new(chrome)
        .args([
            "--headless=new",
            "--disable-gpu",
            "--hide-scrollbars",
            "--force-device-scale-factor=1",
            &format!("--window-size={size}"),
            &shot,
            &url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("failed to launch {}: {e}", chrome.display()))?;
    if !status.success() {
        return Err(format!("{} exited with {status}", chrome.display()));
    }
    let len = fs::metadata(png).map(|m| m.len()).unwrap_or(0);
    if len == 0 {
        return Err(format!("{} did not produce {}", chrome.display(), png.display()));
    }
    Ok(())
}

fn find_chrome() -> Option<PathBuf> {
    if let Ok(p) = env::var("CHROME") {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    let mac = PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
    if mac.is_file() {
        return Some(mac);
    }
    let names = ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "chrome", "msedge"];
    for dir in env::split_paths(&env::var_os("PATH").unwrap_or_default()) {
        for name in names {
            let cand = dir.join(name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}
