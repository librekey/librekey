//! Visual themes ("styles") for the schematic renderer.
//!
//! KDL diagrams refer to semantic palette names (`ink`, `blue-100`, `slate-300`…)
//! and a theme decides the actual color for each name plus a handful of chrome
//! details (grid, frame, shadow, header accent). Raw `#rrggbb` values always pass
//! through untouched.
//!
//! Select a theme with `<schematic style="blueprint" …>` or the CLI
//! `--style` / `--themes` flags.

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub name: &'static str,
    pub label: &'static str,
    pub description: &'static str,

    // Neutrals / surfaces
    bg: &'static str,
    surface: &'static str,
    slate100: &'static str,
    slate200: &'static str,
    slate300: &'static str,
    slate400: &'static str,
    slate500: &'static str,
    ink: &'static str,
    muted: &'static str,
    faint: &'static str,

    // Accents
    blue: &'static str,
    sky: &'static str,
    teal: &'static str,
    green: &'static str,
    amber: &'static str,
    red: &'static str,
    purple: &'static str,
    violet600: &'static str,
    indigo600: &'static str,

    // Tints (50/100) and shades (800/900/950). On dark themes the shades are
    // light foreground colors so text placed on a tint stays readable.
    blue50: &'static str,
    blue100: &'static str,
    blue900: &'static str,
    indigo50: &'static str,
    indigo100: &'static str,
    indigo800: &'static str,
    indigo900: &'static str,
    violet50: &'static str,
    amber50: &'static str,
    amber100: &'static str,
    amber900: &'static str,
    teal50: &'static str,
    teal100: &'static str,
    teal900: &'static str,
    teal950: &'static str,
    green50: &'static str,
    red50: &'static str,

    // Page chrome
    grid_minor: &'static str,
    grid_major: &'static str,
    grid_opacity: &'static str,
    pub grid_default: bool,
    pub frame: bool,
    /// Pinout-poster style: orange banner header, pastel pin/note chips, solid power pills.
    pub poster: bool,
    /// Dot-grid backdrop instead of ruled grid lines.
    pub dots: bool,
    /// Hand-drawn style: handwritten font + wobbly ink filter on shapes.
    pub sketch: bool,
    /// 8-bit pixel style: NES palette, notched block shapes, hard shadows, pixel font.
    pub pixel: bool,
    shadow: &'static str,
    shadow_opacity: &'static str,
    header_accent: &'static str,
    rule: &'static str,
    terminal_fill: &'static str,
    panel_accent: &'static str,
}

impl Theme {
    /// Resolve a semantic palette name (or a raw `#rrggbb` literal) to a CSS color.
    pub fn resolve(&self, name: &str) -> String {
        match name {
            "bg" => self.bg,
            "panel" | "white" => self.surface,
            "slate-100" => self.slate100,
            "slate-200" => self.slate200,
            "slate-300" => self.slate300,
            "slate-400" => self.slate400,
            "slate-500" => self.slate500,
            "ink" => self.ink,
            "muted" => self.muted,
            "faint" => self.faint,
            "blue" => self.blue,
            "sky" => self.sky,
            "teal" => self.teal,
            "green" => self.green,
            "amber" => self.amber,
            "red" => self.red,
            "purple" => self.purple,
            "violet-600" => self.violet600,
            "indigo-600" => self.indigo600,
            "blue-50" => self.blue50,
            "blue-100" => self.blue100,
            "blue-900" => self.blue900,
            "indigo-50" => self.indigo50,
            "indigo-100" => self.indigo100,
            "indigo-800" => self.indigo800,
            "indigo-900" => self.indigo900,
            "violet-50" => self.violet50,
            "amber-50" => self.amber50,
            "amber-100" => self.amber100,
            "amber-900" => self.amber900,
            "teal-50" => self.teal50,
            "teal-100" => self.teal100,
            "teal-900" => self.teal900,
            "teal-950" => self.teal950,
            "green-50" => self.green50,
            "red-50" => self.red50,
            "none" | "transparent" => "none",
            other => other,
        }
        .to_string()
    }

    pub fn shadow(&self) -> (&'static str, &'static str) {
        (self.shadow, self.shadow_opacity)
    }

    pub fn box_shadow_enabled(&self) -> bool {
        self.shadow_opacity != "0" && self.shadow_opacity != "0.0"
    }

    pub fn header_accent(&self) -> &'static str {
        self.header_accent
    }

    pub fn rule(&self) -> &'static str {
        self.rule
    }

    pub fn terminal_fill(&self) -> &'static str {
        self.terminal_fill
    }

    pub fn panel_accent(&self) -> &'static str {
        self.panel_accent
    }

    pub fn surface(&self) -> &'static str {
        self.surface
    }

    pub fn grid(&self) -> (&'static str, &'static str, &'static str) {
        (self.grid_minor, self.grid_major, self.grid_opacity)
    }
}

static THEMES: [Theme; 7] = [
    // ------------------------------------------------------------------ paper
    Theme {
        name: "paper",
        label: "Datasheet",
        description: "warm off-white technical paper, crisp ink, subtle grid",
        bg: "#f6f4ee",
        surface: "#fffdf8",
        slate100: "#f0ece2",
        slate200: "#e6e1d4",
        slate300: "#cfc8b8",
        slate400: "#a29b8a",
        slate500: "#77705f",
        ink: "#1c1a16",
        muted: "#585346",
        faint: "#8c8576",
        blue: "#1f5fa8",
        sky: "#0b6f8a",
        teal: "#0d6b62",
        green: "#1c7a3e",
        amber: "#966200",
        red: "#b3261e",
        purple: "#6b37b8",
        violet600: "#6d3fc4",
        indigo600: "#4a52c9",
        blue50: "#eef3fa",
        blue100: "#dae7f4",
        blue900: "#1b3a5e",
        indigo50: "#eef0fa",
        indigo100: "#dfe3f5",
        indigo800: "#2b2f63",
        indigo900: "#232750",
        violet50: "#f2ecfa",
        amber50: "#fbf3dd",
        amber100: "#f5e4b3",
        amber900: "#5e430a",
        teal50: "#e7f4f0",
        teal100: "#d2ebe4",
        teal900: "#0d4c45",
        teal950: "#0a3b36",
        green50: "#e9f5ec",
        red50: "#fcecea",
        grid_minor: "#efebe0",
        grid_major: "#e4dfd1",
        grid_opacity: "0.7",
        grid_default: true,
        frame: true,
        poster: false,
        dots: false,
        sketch: false,
        pixel: false,
        shadow: "#3d382c",
        shadow_opacity: "0.10",
        header_accent: "#1f5fa8",
        rule: "#c9c2b0",
        terminal_fill: "#fffdf8",
        panel_accent: "#1f5fa8",
    },
    // -------------------------------------------------------------- blueprint
    Theme {
        name: "blueprint",
        label: "Blueprint",
        description: "drafting-blue canvas with pale cyan ink and grid",
        bg: "#0a2a4c",
        surface: "#0d335a",
        slate100: "#103a61",
        slate200: "#15416c",
        slate300: "#355f8a",
        slate400: "#4f7ca6",
        slate500: "#7fa6c8",
        ink: "#eaf4ff",
        muted: "#a9c7e4",
        faint: "#7b9fc2",
        blue: "#7cc4ff",
        sky: "#7dd3fc",
        teal: "#5fe0c8",
        green: "#86e5a6",
        amber: "#f7c95c",
        red: "#ff9b93",
        purple: "#d8b4fe",
        violet600: "#c4b5fd",
        indigo600: "#a5b4fc",
        blue50: "#0f3a61",
        blue100: "#154a79",
        blue900: "#d5eaff",
        indigo50: "#123358",
        indigo100: "#1a416d",
        indigo800: "#d6defc",
        indigo900: "#e8ecff",
        violet50: "#1a3761",
        amber50: "#193b5c",
        amber100: "#224766",
        amber900: "#ffe4a6",
        teal50: "#0f3b54",
        teal100: "#15485f",
        teal900: "#bdf3e8",
        teal950: "#dcfbf4",
        green50: "#113f54",
        red50: "#1c3b5c",
        grid_minor: "#113960",
        grid_major: "#1b4a76",
        grid_opacity: "0.9",
        grid_default: true,
        frame: true,
        poster: false,
        dots: false,
        sketch: false,
        pixel: false,
        shadow: "#020d1a",
        shadow_opacity: "0.35",
        header_accent: "#7cc4ff",
        rule: "#3a6c9b",
        terminal_fill: "#0d335a",
        panel_accent: "#7cc4ff",
    },
    // ------------------------------------------------------------------- dark
    Theme {
        name: "dark",
        label: "Dark",
        description: "modern dark palette for screens and slide decks",
        bg: "#0a1120",
        surface: "#111a2e",
        slate100: "#172238",
        slate200: "#1f2e48",
        slate300: "#2b3c58",
        slate400: "#475b78",
        slate500: "#6b7f9e",
        ink: "#e6edf7",
        muted: "#9fb0c8",
        faint: "#6d809b",
        blue: "#66a8ff",
        sky: "#56ccf2",
        teal: "#3dd6c0",
        green: "#4ade80",
        amber: "#fbbf24",
        red: "#f87171",
        purple: "#c084fc",
        violet600: "#a78bfa",
        indigo600: "#818cf8",
        blue50: "#112a47",
        blue100: "#183b62",
        blue900: "#cfe4ff",
        indigo50: "#191f45",
        indigo100: "#222a5c",
        indigo800: "#cfd7ff",
        indigo900: "#e0e6ff",
        violet50: "#1e1a3f",
        amber50: "#2b2517",
        amber100: "#3b3319",
        amber900: "#fde7a8",
        teal50: "#0f2f2e",
        teal100: "#143b39",
        teal900: "#a7f3e5",
        teal950: "#c8faf0",
        green50: "#122b1f",
        red50: "#2b1719",
        grid_minor: "#0f1a2e",
        grid_major: "#172640",
        grid_opacity: "0.9",
        grid_default: true,
        frame: false,
        poster: false,
        dots: false,
        sketch: false,
        pixel: false,
        shadow: "#000000",
        shadow_opacity: "0.45",
        header_accent: "#56ccf2",
        rule: "#27374f",
        terminal_fill: "#111a2e",
        panel_accent: "#56ccf2",
    },
    // ------------------------------------------------------------------- mono
    Theme {
        name: "mono",
        label: "Mono",
        description: "black-and-white print / line-art style",
        bg: "#ffffff",
        surface: "#ffffff",
        slate100: "#f4f4f4",
        slate200: "#e8e8e8",
        slate300: "#bdbdbd",
        slate400: "#8f8f8f",
        slate500: "#5f5f5f",
        ink: "#111111",
        muted: "#4d4d4d",
        faint: "#808080",
        blue: "#111111",
        sky: "#2e2e2e",
        teal: "#1c1c1c",
        green: "#1c1c1c",
        amber: "#3a3a3a",
        red: "#000000",
        purple: "#2a2a2a",
        violet600: "#333333",
        indigo600: "#111111",
        blue50: "#f7f7f7",
        blue100: "#ececec",
        blue900: "#111111",
        indigo50: "#f7f7f7",
        indigo100: "#ececec",
        indigo800: "#222222",
        indigo900: "#111111",
        violet50: "#f5f5f5",
        amber50: "#f7f7f7",
        amber100: "#ededed",
        amber900: "#111111",
        teal50: "#f7f7f7",
        teal100: "#efefef",
        teal900: "#222222",
        teal950: "#111111",
        green50: "#f7f7f7",
        red50: "#f5f5f5",
        grid_minor: "#eeeeee",
        grid_major: "#e0e0e0",
        grid_opacity: "0.8",
        grid_default: true,
        frame: true,
        poster: false,
        dots: false,
        sketch: false,
        pixel: false,
        shadow: "#000000",
        shadow_opacity: "0",
        header_accent: "#111111",
        rule: "#111111",
        terminal_fill: "#ffffff",
        panel_accent: "#111111",
    },
    // ----------------------------------------------------------------- pinout
    Theme {
        name: "pinout",
        label: "Pinout",
        description: "vivid pinout-poster style: orange banner, pastel function tags, chips",
        bg: "#ffffff",
        surface: "#ffffff",
        slate100: "#f3f4f6",
        slate200: "#e5e7eb",
        slate300: "#d1d5db",
        slate400: "#9ca3af",
        slate500: "#6b7280",
        ink: "#111827",
        muted: "#4b5563",
        faint: "#9ca3af",
        blue: "#0070c0",
        sky: "#0ea5e9",
        teal: "#0d9488",
        green: "#16a34a",
        amber: "#f59e0b",
        red: "#e60012",
        purple: "#9333ea",
        violet600: "#7c3aed",
        indigo600: "#4f46e5",
        blue50: "#eff6ff",
        blue100: "#dbeafe",
        blue900: "#1e3a8a",
        indigo50: "#eef2ff",
        indigo100: "#e0e7ff",
        indigo800: "#3730a3",
        indigo900: "#312e81",
        violet50: "#f5f3ff",
        amber50: "#fffbeb",
        amber100: "#fef3c7",
        amber900: "#92400e",
        teal50: "#f0fdfa",
        teal100: "#ccfbf1",
        teal900: "#115e59",
        teal950: "#134e4a",
        green50: "#f0fdf4",
        red50: "#fef2f2",
        grid_minor: "#f1f5f9",
        grid_major: "#e2e8f0",
        grid_opacity: "0.8",
        grid_default: false,
        frame: false,
        poster: true,
        dots: false,
        sketch: false,
        pixel: false,
        shadow: "#000000",
        shadow_opacity: "0.08",
        header_accent: "#ff6600",
        rule: "#e5e7eb",
        terminal_fill: "#ffffff",
        panel_accent: "#ff6600",
    },
    // ----------------------------------------------------------------- sketch
    Theme {
        name: "sketch",
        label: "Sketch",
        description: "hand-drawn notebook style: handwritten font, wobbly ink lines, warm paper",
        bg: "#fbf8ef",
        surface: "#fffdf6",
        slate100: "#f4efe0",
        slate200: "#eae3cf",
        slate300: "#c9bfa5",
        slate400: "#9a8f75",
        slate500: "#6f644e",
        ink: "#2b2a26",
        muted: "#57534a",
        faint: "#938c7c",
        blue: "#3b6fb5",
        sky: "#3a8fb0",
        teal: "#2f8f80",
        green: "#4b8b4f",
        amber: "#b5792a",
        red: "#c0504d",
        purple: "#7a5aa8",
        violet600: "#7a5cc4",
        indigo600: "#5b63b8",
        blue50: "#eef4fb",
        blue100: "#dce8f6",
        blue900: "#28456e",
        indigo50: "#eef0fa",
        indigo100: "#dfe2f4",
        indigo800: "#333a6b",
        indigo900: "#2b3157",
        violet50: "#f2eef9",
        amber50: "#fbf3e0",
        amber100: "#f6e4bd",
        amber900: "#6a4a16",
        teal50: "#e9f5f1",
        teal100: "#d6ebe4",
        teal900: "#1f584f",
        teal950: "#18463f",
        green50: "#ebf4e9",
        red50: "#f9ebea",
        grid_minor: "#e2d9c2",
        grid_major: "#cfc3a5",
        grid_opacity: "0.9",
        grid_default: true,
        frame: false,
        poster: false,
        dots: true,
        sketch: true,
        pixel: false,
        shadow: "#8a7d5e",
        shadow_opacity: "0.18",
        header_accent: "#b45309",
        rule: "#b9ad90",
        terminal_fill: "#fffdf6",
        panel_accent: "#b45309",
    },
    // ------------------------------------------------------------------ pixel
    Theme {
        name: "pixel",
        label: "8-bit",
        description: "8-bit pixel style: NES palette, blocky notched shapes, hard shadows, pixel font",
        bg: "#0f1020",
        surface: "#1a1d36",
        slate100: "#222644",
        slate200: "#2c3157",
        slate300: "#414878",
        slate400: "#5d659c",
        slate500: "#7e87c2",
        ink: "#f4f6ff",
        muted: "#b6bde6",
        faint: "#7c84b8",
        blue: "#5c94fc",
        sky: "#3cbcfc",
        teal: "#20e0d0",
        green: "#3ad964",
        amber: "#fcd800",
        red: "#ff5c4a",
        purple: "#b878f8",
        violet600: "#b48cff",
        indigo600: "#8c9cff",
        blue50: "#18274a",
        blue100: "#203462",
        blue900: "#d0e0ff",
        indigo50: "#1c2148",
        indigo100: "#262c5c",
        indigo800: "#d6dcff",
        indigo900: "#e8ecff",
        violet50: "#241e46",
        amber50: "#332b12",
        amber100: "#483c14",
        amber900: "#ffec9c",
        teal50: "#103236",
        teal100: "#16444a",
        teal900: "#b4f8f0",
        teal950: "#d8fffb",
        green50: "#12331f",
        red50: "#3a1a1e",
        grid_minor: "#1b1f3c",
        grid_major: "#282d54",
        grid_opacity: "0.9",
        grid_default: true,
        frame: true,
        poster: false,
        dots: false,
        sketch: false,
        pixel: true,
        shadow: "#000000",
        shadow_opacity: "0",
        header_accent: "#fcd800",
        rule: "#414878",
        terminal_fill: "#1a1d36",
        panel_accent: "#3cbcfc",
    },
];

/// Canonical theme names in display order.
pub fn names() -> Vec<&'static str> {
    THEMES.iter().map(|t| t.name).collect()
}

/// All themes in display order.
pub fn all() -> &'static [Theme] {
    &THEMES
}

/// Look up a theme by canonical name or alias (`datasheet`, `default`, `print`, `slate`…).
pub fn lookup(name: &str) -> Option<&'static Theme> {
    let canonical = match name.trim().to_ascii_lowercase().as_str() {
        "paper" | "datasheet" | "default" => "paper",
        "blueprint" | "blue" | "drafting" => "blueprint",
        "dark" | "slate" | "night" => "dark",
        "mono" | "monochrome" | "print" | "bw" => "mono",
        "pinout" | "poster" | "colorful" | "tag" | "sipeed" => "pinout",
        "sketch" | "handdraw" | "handdrawn" | "hand" | "doodle" | "notebook" => "sketch",
        "pixel" | "8bit" | "8-bit" | "pixelart" | "pixel-art" | "nes" | "retro" | "arcade" => "pixel",
        _ => return None,
    };
    THEMES.iter().find(|t| t.name == canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_are_unique_and_aliases_resolve() {
        let mut names: Vec<&str> = all().iter().map(|t| t.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all().len());
        assert!(all().len() >= 5);
        assert_eq!(lookup("datasheet").unwrap().name, "paper");
        assert_eq!(lookup("print").unwrap().name, "mono");
        assert_eq!(lookup("poster").unwrap().name, "pinout");
        assert!(lookup("nonsense").is_none());
        let pinout = lookup("pinout").unwrap();
        assert!(pinout.poster && !pinout.frame && !pinout.grid_default);
        assert_eq!(lookup("handdrawn").unwrap().name, "sketch");
        let sketch = lookup("sketch").unwrap();
        assert!(sketch.sketch && sketch.dots && sketch.grid_default);
        assert_eq!(lookup("8bit").unwrap().name, "pixel");
        assert_eq!(lookup("8-bit").unwrap().name, "pixel");
        let pixel = lookup("pixel").unwrap();
        assert!(pixel.pixel && pixel.frame && !pixel.sketch && !pixel.poster);
    }

    #[test]
    fn raw_hex_and_none_pass_through() {
        let t = lookup("paper").unwrap();
        assert_eq!(t.resolve("#123456"), "#123456");
        assert_eq!(t.resolve("none"), "none");
        assert_eq!(t.resolve("white"), t.surface());
    }
}