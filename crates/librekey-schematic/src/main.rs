//! CLI: `librekey-schematic render [--out-dir DIR] [--no-png] [--style NAME | --themes LIST] <file.kdl>...`
//! or `librekey-schematic check [--style NAME] <file.kdl>...` / `librekey-schematic styles`.

use librekey_schematic::{lookup_theme, render_with_style, theme_names, themes};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const HELP: &str = "\
librekey-schematic — KDL schematic text definitions -> SVG / PNG

USAGE:
    librekey-schematic render [--out-dir DIR] [--no-png] [--style NAME | --themes LIST] <file.kdl>...
    librekey-schematic check [--style NAME] <file.kdl>...
    librekey-schematic styles

OPTIONS:
    --out-dir DIR   write <stem>.svg / <stem>.png here (default: input dir)
    --no-png        only emit SVG (skip headless Chrome rasterization)
    --style NAME    override the document's style (paper, blueprint, dark, mono, pinout, sketch, pixel + aliases)
    --themes LIST   render every listed style (comma separated, or `all`) as <stem>-<style>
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
    if mode == "styles" {
        print_styles();
        return;
    }
    if mode != "render" && mode != "check" {
        // Allow `librekey-schematic file.kdl` as shorthand for render.
        rest = &args[..];
        mode = "render";
    }
    let mut out_dir: Option<PathBuf> = None;
    let mut no_png = false;
    let mut style: Option<String> = None;
    let mut themes_arg: Option<String> = None;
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
            "--style" | "--theme" => {
                i += 1;
                if i >= rest.len() {
                    eprintln!("error: {} requires a style name", rest[i - 1]);
                    std::process::exit(2);
                }
                style = Some(rest[i].clone());
            }
            "--themes" => {
                i += 1;
                if i >= rest.len() {
                    eprintln!("error: --themes requires a comma separated list or `all`");
                    std::process::exit(2);
                }
                themes_arg = Some(rest[i].clone());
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
    if style.is_some() && themes_arg.is_some() {
        eprintln!("error: use either --style or --themes, not both");
        std::process::exit(2);
    }
    if let Some(s) = &style {
        if lookup_theme(s).is_none() {
            eprintln!(
                "error: unknown style {s:?}; available: {}",
                theme_names().join(", ")
            );
            std::process::exit(2);
        }
    }
    let theme_list: Option<Vec<&'static str>> = match &themes_arg {
        None => None,
        Some(raw) => match resolve_theme_list(raw) {
            Ok(v) => Some(v),
            Err(msg) => {
                eprintln!("error: {msg}");
                std::process::exit(2);
            }
        },
    };

    if mode == "check" {
        let mut fail = false;
        let checks: Vec<Option<&str>> = match &theme_list {
            Some(list) => list.iter().map(|t| Some(*t)).collect(),
            None => vec![style.as_deref()],
        };
        for f in &files {
            for st in &checks {
                match check_file(f, *st) {
                    Ok((w, h, used)) => println!("ok   {} ({w} x {h}, style={used})", f.display()),
                    Err(e) => {
                        fail = true;
                        eprintln!("FAIL {}: {e}", f.display());
                    }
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
        eprintln!(
            "note: no Chrome/Chromium found; writing SVG only (set CHROME=/path/to/chrome to enable PNG)"
        );
    }
    let mut fail = false;
    for f in &files {
        let result = match &theme_list {
            Some(list) => render_variants(f, list, out_dir.as_deref(), chrome.as_deref()),
            None => render_file(f, style.as_deref(), out_dir.as_deref(), chrome.as_deref()),
        };
        if let Err(e) = result {
            fail = true;
            eprintln!("FAIL {}: {e}", f.display());
        }
    }
    if fail {
        std::process::exit(1);
    }
}

fn print_styles() {
    println!("{:<10} {:<10} {}", "NAME", "LABEL", "DESCRIPTION");
    for t in themes() {
        println!("{:<10} {:<10} {}", t.name, t.label, t.description);
    }
    println!(
        "\naliases: datasheet/default -> paper, blue -> blueprint, slate/night -> dark, print/monochrome/bw -> mono, poster/colorful/tag/sipeed -> pinout, handdraw/handdrawn/hand/doodle/notebook -> sketch, 8bit/8-bit/nes/retro/arcade/pixelart -> pixel"
    );
}

fn resolve_theme_list(raw: &str) -> Result<Vec<&'static str>, String> {
    if raw.trim() == "all" {
        return Ok(theme_names());
    }
    let mut out = Vec::new();
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let t = lookup_theme(part).ok_or_else(|| {
            format!(
                "unknown style {part:?}; available: {}",
                theme_names().join(", ")
            )
        })?;
        if !out.contains(&t.name) {
            out.push(t.name);
        }
    }
    if out.is_empty() {
        return Err("--themes list is empty".into());
    }
    Ok(out)
}

fn style_of(svg: &str) -> &str {
    svg.lines()
        .next()
        .and_then(|l| l.split("style=").nth(1))
        .and_then(|s| s.strip_suffix(" -->"))
        .unwrap_or("?")
}

fn check_file(path: &Path, style: Option<&str>) -> Result<(u32, u32, String), String> {
    let src = fs::read_to_string(path).map_err(|e| format!("cannot read: {e}"))?;
    let r = render_with_style(&src, style).map_err(|e| e.to_string())?;
    Ok((
        r.width.round() as u32,
        r.height.round() as u32,
        style_of(&r.svg).to_string(),
    ))
}

fn render_file(
    path: &Path,
    style: Option<&str>,
    out_dir: Option<&Path>,
    chrome: Option<&Path>,
) -> Result<(), String> {
    let src = fs::read_to_string(path).map_err(|e| format!("cannot read: {e}"))?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("invalid file name")?;
    let dir = out_dir.map(Path::to_path_buf).unwrap_or_else(|| {
        path.parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf()
    });
    render_one(&src, style, &dir, stem, chrome)
}

fn render_variants(
    path: &Path,
    list: &[&'static str],
    out_dir: Option<&Path>,
    chrome: Option<&Path>,
) -> Result<(), String> {
    let src = fs::read_to_string(path).map_err(|e| format!("cannot read: {e}"))?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("invalid file name")?;
    let dir = out_dir.map(Path::to_path_buf).unwrap_or_else(|| {
        path.parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf()
    });
    for t in list {
        render_one(&src, Some(t), &dir, &format!("{stem}-{t}"), chrome)?;
    }
    Ok(())
}

fn render_one(
    src: &str,
    style: Option<&str>,
    dir: &Path,
    stem: &str,
    chrome: Option<&Path>,
) -> Result<(), String> {
    let r = render_with_style(src, style).map_err(|e| e.to_string())?;
    fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let used = style_of(&r.svg);
    let svg_path = dir.join(format!("{stem}.svg"));
    fs::write(&svg_path, &r.svg)
        .map_err(|e| format!("cannot write {}: {e}", svg_path.display()))?;
    println!(
        "svg  {} ({} B, style={used})",
        svg_path.display(),
        r.svg.len()
    );

    if let Some(chrome) = chrome {
        let png_path = dir.join(format!("{stem}.png"));
        rasterize(chrome, &svg_path, &png_path, r.width, r.height)?;
        println!(
            "png  {} ({} B)",
            png_path.display(),
            fs::metadata(&png_path).map(|m| m.len()).unwrap_or(0)
        );
    }
    Ok(())
}

fn rasterize(chrome: &Path, svg: &Path, png: &Path, w: f64, h: f64) -> Result<(), String> {
    let svg_abs =
        fs::canonicalize(svg).map_err(|e| format!("cannot resolve {}: {e}", svg.display()))?;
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
        svg_abs
            .to_string_lossy()
            .replace(' ', "%20")
            .replace('#', "%23")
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
        return Err(format!(
            "{} did not produce {}",
            chrome.display(),
            png.display()
        ));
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
    let names = [
        "google-chrome",
        "google-chrome-stable",
        "chromium",
        "chromium-browser",
        "chrome",
        "msedge",
    ];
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
