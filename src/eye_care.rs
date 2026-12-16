use eframe::egui::{self, Color32, Stroke, Visuals};
use serde::{Deserialize, Serialize};

/// Native reader appearance presets for the window and rendered PDF pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum EyeTone {
    OriginalColors,
    Original,
    #[serde(alias = "SoftEink")]
    DaylightPaper,
    MatteGray,
    #[default]
    #[serde(alias = "WarmSepia")]
    SepiaBook,
    SageEyeRest,
    VelvetDark,
    GruvboxDark,
    SolarizedDark,
    CatppuccinMocha,
    GraphiteInk,
    MidnightPine,
    IndigoNight,
    #[serde(alias = "DarkNight")]
    SoftDark,
    WarmEvening,
    ForestCalm,
    NordicSlate,
    MidnightOled,
    AmberNight,
    RoseDusk,
    HighContrast,
}

/// One-click curated profiles designed specifically for very sensitive eyes (photophobia,
/// astigmatism halation, dry eye, and long technical book reading).
#[derive(Debug, Clone, Copy)]
pub struct SensitivePreset {
    pub name: &'static str,
    pub hint: &'static str,
    pub tone: EyeTone,
    pub warmth_pct: u8,
    pub dimmer_pct: u8,
    pub contrast_pct: i8,
    pub ink_weight_pct: u8,
    pub sharpness: Sharpness,
    pub calm_colors: bool,
}

pub const SENSITIVE_PRESETS: [SensitivePreset; 7] = [
    SensitivePreset {
        name: "Matte Sage (Day)",
        hint: "Zero-glare soft green paper + gentle charcoal ink for sensitive daytime reading",
        tone: EyeTone::SageEyeRest,
        warmth_pct: 12,
        dimmer_pct: 8,
        contrast_pct: 8,
        ink_weight_pct: 112,
        sharpness: Sharpness::Off,
        calm_colors: true,
    },
    SensitivePreset {
        name: "Warm Kindle Paper",
        hint: "Warm parchment like a Kindle Paperwhite — cuts blue glare without darkening the room",
        tone: EyeTone::SepiaBook,
        warmth_pct: 14,
        dimmer_pct: 6,
        contrast_pct: 10,
        ink_weight_pct: 112,
        sharpness: Sharpness::Off,
        calm_colors: true,
    },
    SensitivePreset {
        name: "Matte E-Ink Gray",
        hint: "Ultra-calm neutral matte gray — lowest visual stimulation for migraines & photophobia",
        tone: EyeTone::MatteGray,
        warmth_pct: 8,
        dimmer_pct: 10,
        contrast_pct: 6,
        ink_weight_pct: 110,
        sharpness: Sharpness::Off,
        calm_colors: true,
    },
    SensitivePreset {
        name: "Velvet Dark (No Halo)",
        hint: "Low-halation dark mode with soft oatmeal ink — prevents astigmatism glow around letters",
        tone: EyeTone::VelvetDark,
        warmth_pct: 16,
        dimmer_pct: 8,
        contrast_pct: 4,
        ink_weight_pct: 106,
        sharpness: Sharpness::Off,
        calm_colors: true,
    },
    SensitivePreset {
        name: "Gruvbox Warm Dark",
        hint: "Earthy charcoal dark paper with warm parchment ink — effortless for hours of dark reading",
        tone: EyeTone::GruvboxDark,
        warmth_pct: 14,
        dimmer_pct: 8,
        contrast_pct: 4,
        ink_weight_pct: 106,
        sharpness: Sharpness::Off,
        calm_colors: true,
    },
    SensitivePreset {
        name: "Solarized Deep Teal",
        hint: "Classic low-strain deep teal dark palette with soft mist-gray ink",
        tone: EyeTone::SolarizedDark,
        warmth_pct: 10,
        dimmer_pct: 6,
        contrast_pct: 4,
        ink_weight_pct: 106,
        sharpness: Sharpness::Off,
        calm_colors: true,
    },
    SensitivePreset {
        name: "Candlelight (No Blue)",
        hint: "Near-zero blue light warm amber night mode for dark rooms before sleep",
        tone: EyeTone::AmberNight,
        warmth_pct: 36,
        dimmer_pct: 16,
        contrast_pct: 8,
        ink_weight_pct: 110,
        sharpness: Sharpness::Off,
        calm_colors: true,
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PresetChoice {
    MatteSage,
    WarmKindle,
    MatteGray,
    VelvetDark,
    GruvboxWarm,
    SolarizedTeal,
    Candlelight,
}

impl PresetChoice {
    pub const ALL: [Self; 7] = [
        Self::MatteSage,
        Self::WarmKindle,
        Self::MatteGray,
        Self::VelvetDark,
        Self::GruvboxWarm,
        Self::SolarizedTeal,
        Self::Candlelight,
    ];

    pub fn preset(self) -> SensitivePreset {
        SENSITIVE_PRESETS[match self {
            Self::MatteSage => 0,
            Self::WarmKindle => 1,
            Self::MatteGray => 2,
            Self::VelvetDark => 3,
            Self::GruvboxWarm => 4,
            Self::SolarizedTeal => 5,
            Self::Candlelight => 6,
        }]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoSchedule {
    pub enabled: bool,
    pub day_start_hour: u8,
    pub night_start_hour: u8,
    pub day_preset: PresetChoice,
    pub night_preset: PresetChoice,
}

impl Default for AutoSchedule {
    fn default() -> Self {
        Self {
            enabled: false,
            day_start_hour: 7,
            night_start_hour: 19,
            day_preset: PresetChoice::MatteSage,
            night_preset: PresetChoice::VelvetDark,
        }
    }
}

impl AutoSchedule {
    pub fn preset_at(self, hour: u8) -> Option<PresetChoice> {
        if !self.enabled || hour > 23 {
            return None;
        }
        let day = self.day_start_hour.min(23);
        let night = self.night_start_hour.min(23);
        let is_day = match day.cmp(&night) {
            std::cmp::Ordering::Less => (day..night).contains(&hour),
            std::cmp::Ordering::Greater => hour >= day || hour < night,
            std::cmp::Ordering::Equal => true,
        };
        Some(if is_day {
            self.day_preset
        } else {
            self.night_preset
        })
    }
}

#[cfg(any(test, not(windows)))]
fn parse_local_hour(output: &[u8]) -> Option<u8> {
    let hour = std::str::from_utf8(output).ok()?.trim().parse().ok()?;
    (hour <= 23).then_some(hour)
}

#[cfg(windows)]
pub fn local_hour() -> Option<u8> {
    let mut now = unsafe { std::mem::zeroed() };
    // SAFETY: GetLocalTime only writes the given structure.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut now) };
    Some(now.wHour as u8)
}

#[cfg(not(windows))]
pub fn local_hour() -> Option<u8> {
    let output = crate::process::command("date").arg("+%H").output().ok()?;
    if output.status.success() {
        parse_local_hour(&output.stdout)
    } else {
        None
    }
}

/// Reads the laptop's current screen backlight percentage (`0..=100`) from Linux sysfs
/// (`/sys/class/backlight/*/brightness`), returning `None` on desktops/VMs without backlight sysfs.
pub fn read_backlight_percent() -> Option<u8> {
    let entries = std::fs::read_dir("/sys/class/backlight").ok()?;
    for entry in entries.flatten() {
        let dir = entry.path();
        let cur: u64 = std::fs::read_to_string(dir.join("brightness"))
            .ok()?
            .trim()
            .parse()
            .ok()?;
        let max: u64 = std::fs::read_to_string(dir.join("max_brightness"))
            .ok()?
            .trim()
            .parse()
            .ok()?;
        if max > 0 {
            let pct = ((cur * 100) / max).min(100) as u8;
            return Some(pct);
        }
    }
    None
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PageVisualAnalysis {
    /// True when the page looks like a faded or gray-background scanned PDF.
    pub is_faded_scan: bool,
    /// True when a clean PDF uses very thin strokes that benefit from gentle +6% ink weight.
    pub has_thin_strokes: bool,
    /// True when empty horizontal whitespace wastes >26% of page width.
    pub wide_margins: bool,
}

/// Fast (<1ms) pixel histogram & margin analysis of a rendered PDF page.
pub fn analyze_page_rgba(rgba: &[u8], width: usize, height: usize) -> PageVisualAnalysis {
    if width < 64 || height < 64 || rgba.len() < width * height * 4 {
        return PageVisualAnalysis::default();
    }

    let mut hist = [0u32; 256];
    let mut total = 0u32;
    let mut min_x = width;
    let mut max_x = 0usize;

    for y in (0..height).step_by(3) {
        let row = y * width;
        for x in (0..width).step_by(3) {
            let off = (row + x) * 4;
            let lum = (0.299 * rgba[off] as f32
                + 0.587 * rgba[off + 1] as f32
                + 0.114 * rgba[off + 2] as f32)
                .clamp(0.0, 255.0) as usize;
            hist[lum] += 1;
            total += 1;
            if lum < 232 {
                if x < min_x {
                    min_x = x;
                }
                if x > max_x {
                    max_x = x;
                }
            }
        }
    }
    if total < 64 {
        return PageVisualAnalysis::default();
    }

    let low_target = (total as f32 * 0.01) as u32;
    let high_target = (total as f32 * 0.96) as u32;
    let mut acc = 0u32;
    let mut black = 0usize;
    let mut white = 255usize;
    for (bin, &count) in hist.iter().enumerate() {
        acc += count;
        if acc >= low_target && black == 0 {
            black = bin;
        }
        if acc >= high_target {
            white = bin;
            break;
        }
    }

    let is_light_page = white >= 170;
    let is_faded_scan = is_light_page && (white < 234 || (black > 52 && white - black < 185));

    let solid_dark: u32 = hist[0..=55].iter().sum();
    let mid_gray: u32 = hist[90..=185].iter().sum();
    let has_thin_strokes =
        !is_faded_scan && solid_dark > 10 && mid_gray > solid_dark.saturating_mul(3);

    let wide_margins = if max_x > min_x {
        let used = (max_x - min_x) as f32 / width as f32;
        used > 0.30 && used < 0.74
    } else {
        false
    };

    PageVisualAnalysis {
        is_faded_scan,
        has_thin_strokes,
        wide_margins,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BestViewRecommendation {
    pub tone: EyeTone,
    pub warmth_pct: u8,
    pub dimmer_pct: u8,
    pub contrast_pct: i8,
    pub ink_weight_pct: u8,
    pub sharpness: Sharpness,
    pub auto_levels: bool,
    pub calm_colors: bool,
    pub recommend_crop_margins: bool,
    pub reason: String,
}

/// Automatically picks the gentlest, sharpest reading view based on laptop screen brightness,
/// local circadian time of day, and the current PDF page's scan/vector/margin characteristics.
pub fn recommend_best_eye_view(
    hour: Option<u8>,
    backlight_pct: Option<u8>,
    page: Option<PageVisualAnalysis>,
) -> BestViewRecommendation {
    let h = hour.unwrap_or(12);
    let late_night = !(6..22).contains(&h);
    let evening = (18..22).contains(&h);

    let (tone, warmth_pct, dimmer_pct, env_label) = match (backlight_pct, late_night, evening) {
        (Some(b), true, _) if b < 25 => (
            EyeTone::AmberNight,
            34,
            14,
            format!("Late night ({h:02}:00, {b}% screen)"),
        ),
        (Some(b), _, _) if b < 32 => (
            EyeTone::VelvetDark,
            20,
            10,
            format!("Dark room ({b}% screen, {h:02}:00)"),
        ),
        (_, true, _) => (
            EyeTone::VelvetDark,
            24,
            12,
            format!("Late night ({h:02}:00)"),
        ),
        (Some(b), false, true) if b <= 65 => (
            EyeTone::GruvboxDark,
            16,
            6,
            format!("Evening ({h:02}:00, {b}% screen)"),
        ),
        (None, false, true) => (EyeTone::GruvboxDark, 16, 6, format!("Evening ({h:02}:00)")),
        (Some(b), false, false) if b < 72 => (
            EyeTone::SepiaBook,
            12,
            4,
            format!("Indoor daylight ({b}% screen, {h:02}:00)"),
        ),
        (Some(b), _, _) => (
            EyeTone::SageEyeRest,
            10,
            6,
            format!("Bright room ({b}% screen, {h:02}:00)"),
        ),
        (None, false, false) => (EyeTone::SageEyeRest, 10, 6, format!("Daytime ({h:02}:00)")),
    };

    let analysis = page.unwrap_or_default();
    let (contrast_pct, ink_weight_pct, sharpness, auto_levels, doc_label) =
        if analysis.is_faded_scan {
            (10, 114, Sharpness::Crisp, true, "faded scan")
        } else if analysis.has_thin_strokes {
            (0, 106, Sharpness::Off, false, "thin-stroke vector PDF")
        } else {
            (0, 100, Sharpness::Off, false, "clean vector PDF")
        };

    let crop_note = if analysis.wide_margins {
        " + Crop Margins"
    } else {
        ""
    };
    let reason = format!(
        "Auto Best View: {env_label} + {doc_label} -> {} (Warmth {warmth_pct}%, Contrast {contrast_pct}%, Ink {ink_weight_pct}%{crop_note})",
        tone.short_name()
    );

    BestViewRecommendation {
        tone,
        warmth_pct,
        dimmer_pct,
        contrast_pct,
        ink_weight_pct,
        sharpness,
        auto_levels,
        calm_colors: true,
        recommend_crop_margins: analysis.wide_margins,
        reason,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Sharpness {
    #[default]
    Off,
    Crisp,
    UltraCrisp,
}

impl Sharpness {
    pub const ALL: [Sharpness; 3] = [Sharpness::Off, Sharpness::Crisp, Sharpness::UltraCrisp];

    pub fn label(self) -> &'static str {
        match self {
            Sharpness::Off => "Smooth Print (Default)",
            Sharpness::Crisp => "Gentle Crisp",
            Sharpness::UltraCrisp => "Scan Sharpen",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EyeCareProfile {
    pub tone: EyeTone,
    pub brightness_pct: u8,
    /// Blue-light amber shield: 0..=75
    pub warmth_pct: u8,
    /// Extra screen brightness dimmer: 0..=45
    pub dimmer_pct: u8,
    /// Perceptual text contrast boost: -20..=50 (default +20)
    pub contrast_pct: i8,
    /// Ink weight / stroke fullness: 75..=160 (100 = neutral, 122 = crisp book print)
    pub ink_weight_pct: u8,
    /// Luminance unsharp mask for razor-sharp typography
    pub sharpness: Sharpness,
    /// Keeps charts/code colors natural in dark themes instead of photo-negative inversion
    pub preserve_dark_colors: bool,
    /// Automatically normalizes gray paper & faded ink on scanned/low-contrast PDFs
    pub auto_levels: bool,
    /// Softens overly vivid neon colors in links/diagrams to prevent eye glare
    pub calm_colors: bool,
}

pub const BRIGHTNESS_RANGE: std::ops::RangeInclusive<u8> = 35..=150;
pub const DEFAULT_BRIGHTNESS: u8 = 100;

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub is_dark: bool,
    pub canvas_bg: Color32,
    pub panel_bg: Color32,
    pub widget_bg: Color32,
    pub widget_hover: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub swatch: Color32,
    /// Exact PDF paper background RGB (for white page areas)
    pub paper_rgb: [f32; 3],
    /// Exact PDF ink foreground RGB (for black text areas)
    pub ink_rgb: [f32; 3],
}

impl EyeTone {
    pub const ALL: [EyeTone; 21] = [
        EyeTone::OriginalColors,
        EyeTone::Original,
        EyeTone::DaylightPaper,
        EyeTone::MatteGray,
        EyeTone::SepiaBook,
        EyeTone::SageEyeRest,
        EyeTone::VelvetDark,
        EyeTone::GruvboxDark,
        EyeTone::SolarizedDark,
        EyeTone::CatppuccinMocha,
        EyeTone::GraphiteInk,
        EyeTone::MidnightPine,
        EyeTone::IndigoNight,
        EyeTone::SoftDark,
        EyeTone::WarmEvening,
        EyeTone::ForestCalm,
        EyeTone::NordicSlate,
        EyeTone::MidnightOled,
        EyeTone::AmberNight,
        EyeTone::RoseDusk,
        EyeTone::HighContrast,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EyeTone::OriginalColors => "Original Colors",
            EyeTone::Original => "Original Paper",
            EyeTone::DaylightPaper => "Daylight E-Ink",
            EyeTone::MatteGray => "Matte E-Ink Gray (Ultra-Calm)",
            EyeTone::SepiaBook => "Sepia Book",
            EyeTone::SageEyeRest => "Sage Eye-Rest",
            EyeTone::VelvetDark => "Velvet Dark (Zero Halation)",
            EyeTone::GruvboxDark => "Gruvbox Warm Dark",
            EyeTone::SolarizedDark => "Solarized Deep Teal",
            EyeTone::CatppuccinMocha => "Mocha Velvet Dark",
            EyeTone::GraphiteInk => "Graphite Ink (Neutral Dark)",
            EyeTone::MidnightPine => "Midnight Pine Dark",
            EyeTone::IndigoNight => "Indigo Velvet Night",
            EyeTone::SoftDark => "Soft Dark (Slate)",
            EyeTone::WarmEvening => "Warm Espresso",
            EyeTone::ForestCalm => "Forest Calm",
            EyeTone::NordicSlate => "Nordic Slate",
            EyeTone::MidnightOled => "Midnight OLED",
            EyeTone::AmberNight => "Amber Night (No Blue)",
            EyeTone::RoseDusk => "Rose Dusk",
            EyeTone::HighContrast => "High Contrast",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            EyeTone::OriginalColors => "Original Colors",
            EyeTone::Original => "Original",
            EyeTone::DaylightPaper => "Daylight",
            EyeTone::MatteGray => "Matte Gray",
            EyeTone::SepiaBook => "Sepia",
            EyeTone::SageEyeRest => "Sage",
            EyeTone::VelvetDark => "Velvet Dark",
            EyeTone::GruvboxDark => "Gruvbox",
            EyeTone::SolarizedDark => "Solarized",
            EyeTone::CatppuccinMocha => "Mocha",
            EyeTone::GraphiteInk => "Graphite",
            EyeTone::MidnightPine => "Pine Dark",
            EyeTone::IndigoNight => "Indigo",
            EyeTone::SoftDark => "Soft Dark",
            EyeTone::WarmEvening => "Warm",
            EyeTone::ForestCalm => "Forest",
            EyeTone::NordicSlate => "Nord",
            EyeTone::MidnightOled => "OLED",
            EyeTone::AmberNight => "Amber",
            EyeTone::RoseDusk => "Dusk",
            EyeTone::HighContrast => "Contrast",
        }
    }

    pub fn palette(self) -> ThemePalette {
        match self {
            EyeTone::OriginalColors => ThemePalette {
                swatch: Color32::WHITE,
                paper_rgb: [255.0; 3],
                ink_rgb: [0.0; 3],
                ..EyeTone::GraphiteInk.palette()
            },
            EyeTone::Original => ThemePalette {
                is_dark: false,
                canvas_bg: Color32::from_rgb(226, 231, 238),
                panel_bg: Color32::from_rgb(245, 247, 250),
                widget_bg: Color32::from_rgb(233, 237, 243),
                widget_hover: Color32::from_rgb(218, 224, 234),
                border: Color32::from_rgb(196, 204, 216),
                text: Color32::from_rgb(20, 25, 34),
                muted: Color32::from_rgb(90, 100, 116),
                accent: Color32::from_rgb(37, 99, 235),
                swatch: Color32::from_rgb(253, 253, 254),
                paper_rgb: [255.0, 255.0, 255.0],
                ink_rgb: [12.0, 14.0, 18.0],
            },
            EyeTone::DaylightPaper => ThemePalette {
                is_dark: false,
                canvas_bg: Color32::from_rgb(214, 210, 200),
                panel_bg: Color32::from_rgb(235, 232, 223),
                widget_bg: Color32::from_rgb(223, 219, 209),
                widget_hover: Color32::from_rgb(209, 204, 193),
                border: Color32::from_rgb(186, 180, 168),
                text: Color32::from_rgb(30, 28, 24),
                muted: Color32::from_rgb(98, 93, 84),
                accent: Color32::from_rgb(48, 106, 164),
                swatch: Color32::from_rgb(240, 237, 228),
                paper_rgb: [242.0, 239.0, 230.0],
                ink_rgb: [22.0, 21.0, 18.0],
            },
            EyeTone::MatteGray => ThemePalette {
                is_dark: false,
                canvas_bg: Color32::from_rgb(194, 193, 188),
                panel_bg: Color32::from_rgb(213, 212, 207),
                widget_bg: Color32::from_rgb(201, 200, 195),
                widget_hover: Color32::from_rgb(187, 186, 181),
                border: Color32::from_rgb(166, 165, 160),
                text: Color32::from_rgb(42, 43, 45),
                muted: Color32::from_rgb(96, 97, 99),
                accent: Color32::from_rgb(72, 108, 132),
                swatch: Color32::from_rgb(216, 215, 210),
                paper_rgb: [216.0, 215.0, 210.0],
                ink_rgb: [42.0, 43.0, 45.0],
            },
            EyeTone::SepiaBook => ThemePalette {
                is_dark: false,
                canvas_bg: Color32::from_rgb(219, 203, 176),
                panel_bg: Color32::from_rgb(240, 229, 207),
                widget_bg: Color32::from_rgb(228, 214, 188),
                widget_hover: Color32::from_rgb(214, 197, 168),
                border: Color32::from_rgb(191, 171, 140),
                text: Color32::from_rgb(38, 28, 18),
                muted: Color32::from_rgb(102, 83, 62),
                accent: Color32::from_rgb(162, 90, 34),
                swatch: Color32::from_rgb(244, 232, 204),
                paper_rgb: [244.0, 233.0, 207.0],
                ink_rgb: [34.0, 24.0, 14.0],
            },
            EyeTone::SageEyeRest => ThemePalette {
                is_dark: false,
                canvas_bg: Color32::from_rgb(196, 212, 198),
                panel_bg: Color32::from_rgb(220, 232, 221),
                widget_bg: Color32::from_rgb(206, 220, 208),
                widget_hover: Color32::from_rgb(190, 208, 193),
                border: Color32::from_rgb(162, 184, 166),
                text: Color32::from_rgb(21, 35, 25),
                muted: Color32::from_rgb(72, 98, 78),
                accent: Color32::from_rgb(40, 120, 76),
                swatch: Color32::from_rgb(216, 234, 218),
                paper_rgb: [222.0, 236.0, 223.0],
                ink_rgb: [20.0, 34.0, 23.0],
            },
            EyeTone::VelvetDark => ThemePalette {
                is_dark: true,
                canvas_bg: Color32::from_rgb(22, 25, 30),
                panel_bg: Color32::from_rgb(28, 32, 38),
                widget_bg: Color32::from_rgb(39, 44, 52),
                widget_hover: Color32::from_rgb(51, 57, 67),
                border: Color32::from_rgb(60, 67, 78),
                text: Color32::from_rgb(196, 201, 208),
                muted: Color32::from_rgb(136, 143, 154),
                accent: Color32::from_rgb(120, 168, 196),
                swatch: Color32::from_rgb(30, 34, 41),
                // Soft low-halation charcoal paper + muted oatmeal ink (prevents astigmatism glow)
                paper_rgb: [27.0, 31.0, 37.0],
                ink_rgb: [194.0, 199.0, 206.0],
            },
            EyeTone::GruvboxDark => ThemePalette {
                is_dark: true,
                canvas_bg: Color32::from_rgb(32, 30, 28),
                panel_bg: Color32::from_rgb(40, 40, 40),
                widget_bg: Color32::from_rgb(56, 52, 49),
                widget_hover: Color32::from_rgb(72, 66, 61),
                border: Color32::from_rgb(88, 80, 72),
                text: Color32::from_rgb(224, 208, 174),
                muted: Color32::from_rgb(168, 153, 132),
                accent: Color32::from_rgb(215, 153, 33),
                swatch: Color32::from_rgb(46, 42, 39),
                paper_rgb: [40.0, 39.0, 37.0],
                ink_rgb: [223.0, 207.0, 168.0],
            },
            EyeTone::SolarizedDark => ThemePalette {
                is_dark: true,
                canvas_bg: Color32::from_rgb(0, 33, 42),
                panel_bg: Color32::from_rgb(0, 43, 54),
                widget_bg: Color32::from_rgb(7, 54, 66),
                widget_hover: Color32::from_rgb(16, 70, 84),
                border: Color32::from_rgb(28, 88, 102),
                text: Color32::from_rgb(172, 190, 190),
                muted: Color32::from_rgb(112, 138, 144),
                accent: Color32::from_rgb(42, 161, 152),
                swatch: Color32::from_rgb(4, 50, 62),
                paper_rgb: [0.0, 43.0, 54.0],
                ink_rgb: [176.0, 194.0, 194.0],
            },
            EyeTone::CatppuccinMocha => ThemePalette {
                is_dark: true,
                canvas_bg: Color32::from_rgb(24, 24, 37),
                panel_bg: Color32::from_rgb(30, 30, 46),
                widget_bg: Color32::from_rgb(44, 45, 64),
                widget_hover: Color32::from_rgb(58, 60, 84),
                border: Color32::from_rgb(74, 77, 104),
                text: Color32::from_rgb(205, 214, 244),
                muted: Color32::from_rgb(147, 153, 178),
                accent: Color32::from_rgb(137, 180, 250),
                swatch: Color32::from_rgb(34, 34, 52),
                paper_rgb: [30.0, 30.0, 46.0],
                ink_rgb: [204.0, 212.0, 240.0],
            },
            EyeTone::GraphiteInk => ThemePalette {
                is_dark: true,
                canvas_bg: Color32::from_rgb(26, 28, 30),
                panel_bg: Color32::from_rgb(33, 35, 38),
                widget_bg: Color32::from_rgb(46, 49, 53),
                widget_hover: Color32::from_rgb(60, 63, 68),
                border: Color32::from_rgb(72, 76, 82),
                text: Color32::from_rgb(202, 206, 210),
                muted: Color32::from_rgb(142, 147, 153),
                accent: Color32::from_rgb(148, 176, 202),
                swatch: Color32::from_rgb(36, 38, 41),
                paper_rgb: [32.0, 34.0, 37.0],
                ink_rgb: [200.0, 204.0, 208.0],
            },
            EyeTone::MidnightPine => ThemePalette {
                is_dark: true,
                canvas_bg: Color32::from_rgb(14, 22, 19),
                panel_bg: Color32::from_rgb(19, 29, 26),
                widget_bg: Color32::from_rgb(29, 44, 39),
                widget_hover: Color32::from_rgb(40, 59, 52),
                border: Color32::from_rgb(52, 74, 66),
                text: Color32::from_rgb(198, 218, 208),
                muted: Color32::from_rgb(132, 160, 148),
                accent: Color32::from_rgb(94, 196, 152),
                swatch: Color32::from_rgb(22, 35, 31),
                paper_rgb: [19.0, 29.0, 26.0],
                ink_rgb: [200.0, 220.0, 210.0],
            },
            EyeTone::IndigoNight => ThemePalette {
                is_dark: true,
                canvas_bg: Color32::from_rgb(17, 21, 34),
                panel_bg: Color32::from_rgb(22, 27, 42),
                widget_bg: Color32::from_rgb(34, 41, 62),
                widget_hover: Color32::from_rgb(46, 56, 84),
                border: Color32::from_rgb(58, 70, 102),
                text: Color32::from_rgb(204, 214, 232),
                muted: Color32::from_rgb(140, 154, 182),
                accent: Color32::from_rgb(129, 162, 248),
                swatch: Color32::from_rgb(26, 33, 52),
                paper_rgb: [22.0, 27.0, 42.0],
                ink_rgb: [204.0, 214.0, 232.0],
            },
            EyeTone::SoftDark => ThemePalette {
                is_dark: true,
                canvas_bg: Color32::from_rgb(15, 19, 26),
                panel_bg: Color32::from_rgb(22, 28, 38),
                widget_bg: Color32::from_rgb(33, 41, 56),
                widget_hover: Color32::from_rgb(46, 56, 76),
                border: Color32::from_rgb(54, 65, 86),
                text: Color32::from_rgb(232, 238, 246),
                muted: Color32::from_rgb(148, 163, 184),
                accent: Color32::from_rgb(56, 189, 248),
                swatch: Color32::from_rgb(24, 31, 44),
                paper_rgb: [22.0, 27.0, 36.0],
                ink_rgb: [232.0, 238.0, 246.0],
            },
            EyeTone::WarmEvening => ThemePalette {
                is_dark: true,
                canvas_bg: Color32::from_rgb(22, 17, 14),
                panel_bg: Color32::from_rgb(31, 24, 20),
                widget_bg: Color32::from_rgb(45, 35, 29),
                widget_hover: Color32::from_rgb(61, 47, 38),
                border: Color32::from_rgb(76, 58, 46),
                text: Color32::from_rgb(244, 230, 210),
                muted: Color32::from_rgb(176, 152, 126),
                accent: Color32::from_rgb(245, 158, 11),
                swatch: Color32::from_rgb(42, 31, 24),
                paper_rgb: [29.0, 23.0, 18.0],
                ink_rgb: [242.0, 226.0, 202.0],
            },
            EyeTone::ForestCalm => ThemePalette {
                is_dark: true,
                canvas_bg: Color32::from_rgb(14, 22, 17),
                panel_bg: Color32::from_rgb(20, 31, 25),
                widget_bg: Color32::from_rgb(31, 47, 38),
                widget_hover: Color32::from_rgb(42, 63, 51),
                border: Color32::from_rgb(52, 77, 63),
                text: Color32::from_rgb(232, 244, 236),
                muted: Color32::from_rgb(148, 178, 160),
                accent: Color32::from_rgb(52, 211, 153),
                swatch: Color32::from_rgb(22, 40, 30),
                paper_rgb: [19.0, 29.0, 23.0],
                ink_rgb: [228.0, 242.0, 232.0],
            },
            EyeTone::NordicSlate => ThemePalette {
                is_dark: true,
                canvas_bg: Color32::from_rgb(34, 40, 52),
                panel_bg: Color32::from_rgb(44, 50, 62),
                widget_bg: Color32::from_rgb(57, 64, 80),
                widget_hover: Color32::from_rgb(74, 84, 104),
                border: Color32::from_rgb(80, 91, 113),
                text: Color32::from_rgb(238, 241, 246),
                muted: Color32::from_rgb(180, 191, 208),
                accent: Color32::from_rgb(136, 192, 208),
                swatch: Color32::from_rgb(48, 58, 76),
                paper_rgb: [42.0, 48.0, 60.0],
                ink_rgb: [238.0, 242.0, 248.0],
            },
            EyeTone::MidnightOled => ThemePalette {
                is_dark: true,
                canvas_bg: Color32::from_rgb(4, 5, 8),
                panel_bg: Color32::from_rgb(10, 12, 16),
                widget_bg: Color32::from_rgb(20, 23, 30),
                widget_hover: Color32::from_rgb(32, 37, 47),
                border: Color32::from_rgb(40, 46, 58),
                text: Color32::from_rgb(226, 232, 242),
                muted: Color32::from_rgb(134, 144, 162),
                accent: Color32::from_rgb(96, 165, 250),
                swatch: Color32::from_rgb(8, 10, 14),
                paper_rgb: [8.0, 10.0, 13.0],
                ink_rgb: [224.0, 230.0, 240.0],
            },
            EyeTone::AmberNight => ThemePalette {
                is_dark: true,
                canvas_bg: Color32::from_rgb(16, 11, 6),
                panel_bg: Color32::from_rgb(24, 17, 10),
                widget_bg: Color32::from_rgb(40, 28, 16),
                widget_hover: Color32::from_rgb(56, 39, 21),
                border: Color32::from_rgb(75, 52, 26),
                text: Color32::from_rgb(248, 212, 144),
                muted: Color32::from_rgb(184, 142, 86),
                accent: Color32::from_rgb(251, 191, 36),
                swatch: Color32::from_rgb(34, 23, 11),
                paper_rgb: [20.0, 14.0, 7.0],
                ink_rgb: [246.0, 196.0, 112.0],
            },
            EyeTone::RoseDusk => ThemePalette {
                is_dark: true,
                canvas_bg: Color32::from_rgb(26, 20, 30),
                panel_bg: Color32::from_rgb(35, 27, 41),
                widget_bg: Color32::from_rgb(50, 39, 59),
                widget_hover: Color32::from_rgb(66, 51, 78),
                border: Color32::from_rgb(82, 64, 96),
                text: Color32::from_rgb(244, 232, 244),
                muted: Color32::from_rgb(182, 160, 188),
                accent: Color32::from_rgb(244, 114, 182),
                swatch: Color32::from_rgb(46, 34, 54),
                paper_rgb: [31.0, 24.0, 36.0],
                ink_rgb: [242.0, 228.0, 242.0],
            },
            EyeTone::HighContrast => ThemePalette {
                is_dark: true,
                canvas_bg: Color32::from_rgb(2, 2, 4),
                panel_bg: Color32::from_rgb(8, 8, 12),
                widget_bg: Color32::from_rgb(22, 22, 28),
                widget_hover: Color32::from_rgb(38, 38, 48),
                border: Color32::from_rgb(112, 120, 138),
                text: Color32::from_rgb(255, 255, 255),
                muted: Color32::from_rgb(196, 204, 218),
                accent: Color32::from_rgb(250, 204, 21),
                swatch: Color32::from_rgb(10, 10, 14),
                paper_rgb: [4.0, 4.0, 6.0],
                ink_rgb: [255.0, 255.0, 252.0],
            },
        }
    }
}

fn tint_ui_color(c: Color32, warmth_pct: u8, dimmer_pct: u8) -> Color32 {
    let warmth = (warmth_pct.min(75) as f32) / 100.0;
    let dimmer = 1.0 - ((dimmer_pct.min(45) as f32) / 100.0);
    let mut r = c.r() as f32;
    let mut g = c.g() as f32;
    let mut b = c.b() as f32;
    if warmth > 0.0 {
        r *= 1.0 + warmth * 0.04;
        g *= 1.0 - warmth * 0.14;
        b *= 1.0 - warmth * 0.52;
    }
    if dimmer_pct > 0 {
        r *= dimmer;
        g *= dimmer;
        b *= dimmer;
    }
    Color32::from_rgb(clamp_u8(r), clamp_u8(g), clamp_u8(b))
}

fn adjust_brightness(rgb: [u8; 3], brightness_pct: u16) -> [u8; 3] {
    let peak = u16::from(rgb[0].max(rgb[1]).max(rgb[2]));
    // Apply the same gain to every channel, limiting it before any channel clips.
    let (numerator, denominator) = if peak * brightness_pct > 255 * 100 {
        (255, peak)
    } else {
        (brightness_pct, 100)
    };
    rgb.map(|channel| ((u16::from(channel) * numerator + denominator / 2) / denominator) as u8)
}

pub fn display_palette(
    profile: EyeCareProfile,
    previous: Option<(EyeCareProfile, f32)>,
) -> ThemePalette {
    let mut palette = profile.tone.palette();
    let brightness_pct = brightness_amount(profile);
    let tint = |color| {
        let color = if profile.tone == EyeTone::OriginalColors {
            color
        } else {
            tint_ui_color(color, profile.warmth_pct, profile.dimmer_pct)
        };
        if brightness_pct == u16::from(DEFAULT_BRIGHTNESS) {
            color
        } else {
            let [r, g, b] = adjust_brightness([color.r(), color.g(), color.b()], brightness_pct);
            Color32::from_rgb(r, g, b)
        }
    };
    palette.canvas_bg = tint(palette.canvas_bg);
    palette.panel_bg = tint(palette.panel_bg);
    palette.widget_bg = tint(palette.widget_bg);
    palette.widget_hover = tint(palette.widget_hover);
    palette.border = tint(palette.border);
    palette.text = tint(palette.text);
    palette.muted = tint(palette.muted);
    palette.accent = tint(palette.accent);
    if let Some((old, fraction)) = previous {
        let old = display_palette(old, None);
        palette.is_dark = if fraction < 0.5 {
            old.is_dark
        } else {
            palette.is_dark
        };
        palette.canvas_bg = mix_color(old.canvas_bg, palette.canvas_bg, fraction);
        palette.panel_bg = mix_color(old.panel_bg, palette.panel_bg, fraction);
        palette.widget_bg = mix_color(old.widget_bg, palette.widget_bg, fraction);
        palette.widget_hover = mix_color(old.widget_hover, palette.widget_hover, fraction);
        palette.border = mix_color(old.border, palette.border, fraction);
        palette.text = mix_color(old.text, palette.text, fraction);
        palette.muted = mix_color(old.muted, palette.muted, fraction);
        palette.accent = mix_color(old.accent, palette.accent, fraction);
    }
    palette
}

fn mix_color(from: Color32, to: Color32, fraction: f32) -> Color32 {
    let channel = |i| egui::lerp(f32::from(from[i])..=f32::from(to[i]), fraction).round() as u8;
    Color32::from_rgb(channel(0), channel(1), channel(2))
}

/// Applies the display palette to the native UI.
pub fn apply_egui_theme(ctx: &egui::Context, p: ThemePalette) {
    let mut visuals = if p.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.panel_fill = p.panel_bg;
    visuals.window_fill = p.panel_bg;
    visuals.extreme_bg_color = p.canvas_bg;
    visuals.faint_bg_color = p.widget_bg;
    visuals.override_text_color = Some(p.text);
    visuals.selection.bg_fill = p
        .accent
        .linear_multiply(if p.is_dark { 0.35 } else { 0.25 });
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);
    visuals.hyperlink_color = p.accent;
    visuals.window_rounding = egui::Rounding::same(10.0);
    visuals.menu_rounding = egui::Rounding::same(8.0);
    visuals.window_stroke = Stroke::new(0.75_f32, p.border);
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 4.0),
        blur: 14.0,
        spread: 0.0,
        color: Color32::from_black_alpha(if p.is_dark { 90 } else { 28 }),
    };

    visuals.widgets.noninteractive.bg_fill = p.panel_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(0.75_f32, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(6.0);

    // GNOME Papers-style calm flat pill buttons (no heavy boxy outlines when idle)
    visuals.widgets.inactive.bg_fill = p.widget_bg;
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text);
    visuals.widgets.inactive.rounding = egui::Rounding::same(6.0);

    visuals.widgets.hovered.bg_fill = p.widget_hover;
    visuals.widgets.hovered.weak_bg_fill = p.widget_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::NONE;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text);
    visuals.widgets.hovered.rounding = egui::Rounding::same(6.0);

    visuals.widgets.active.bg_fill = p.widget_hover;
    visuals.widgets.active.weak_bg_fill = p.widget_hover;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent.linear_multiply(0.55));
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text);
    visuals.widgets.active.rounding = egui::Rounding::same(6.0);

    visuals.widgets.open.bg_fill = p.widget_hover;
    visuals.widgets.open.weak_bg_fill = p.widget_hover;
    visuals.widgets.open.bg_stroke = Stroke::NONE;
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.text);
    visuals.widgets.open.rounding = egui::Rounding::same(6.0);

    ctx.set_visuals(visuals);
}

#[inline]
fn clamp_u8(v: f32) -> u8 {
    v.clamp(0.0, 255.0) as u8
}

/// Fast luminance-only 3x3 cross unsharp mask with noise threshold.
/// Crisp glyph edges without color fringing or flat-paper grain.
fn sharpen_luminance_in_place(rgba: &mut [u8], width: usize, height: usize, sharpness: Sharpness) {
    let (amount, threshold) = match sharpness {
        Sharpness::Off => return,
        Sharpness::Crisp => (0.22_f32, 8.0_f32),
        Sharpness::UltraCrisp => (0.48_f32, 5.0_f32),
    };
    if width < 3 || height < 3 || rgba.len() < width * height * 4 {
        return;
    }

    let pixel_count = width * height;
    let mut lum = vec![0.0_f32; pixel_count];
    for (i, px) in rgba.chunks_exact(4).enumerate() {
        lum[i] = 0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32;
    }

    for y in 1..(height - 1) {
        let row = y * width;
        for x in 1..(width - 1) {
            let idx = row + x;
            let c = lum[idx];
            let avg = 0.25 * (lum[idx - 1] + lum[idx + 1] + lum[idx - width] + lum[idx + width]);
            let diff = c - avg;
            if diff.abs() > threshold {
                let delta = diff * amount;
                let off = idx * 4;
                rgba[off] = clamp_u8(rgba[off] as f32 + delta);
                rgba[off + 1] = clamp_u8(rgba[off + 1] as f32 + delta);
                rgba[off + 2] = clamp_u8(rgba[off + 2] as f32 + delta);
            }
        }
    }
}

/// Estimates safe (black_point, white_point) luminance endpoints (0.0..=1.0) from a sampled
/// histogram so faded scans and gray-background PDFs gain crisp paper-to-ink contrast without
/// clipping photos or dark cover pages.
fn estimate_auto_levels(rgba: &[u8]) -> (f32, f32) {
    let mut hist = [0u32; 256];
    let mut total = 0u32;
    // Sample every 4th pixel for speed (<0.5ms on a 2000px page)
    for px in rgba.chunks_exact(16) {
        let y = (0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32)
            .clamp(0.0, 255.0) as usize;
        hist[y] += 1;
        total += 1;
    }
    if total < 64 {
        return (0.0, 1.0);
    }

    let low_target = (total as f32 * 0.008) as u32;
    let high_target = (total as f32 * 0.96) as u32;
    let mut acc = 0u32;
    let mut black = 0usize;
    let mut white = 255usize;
    for (bin, &count) in hist.iter().enumerate() {
        acc += count;
        if acc >= low_target && black == 0 {
            black = bin;
        }
        if acc >= high_target {
            white = bin;
            break;
        }
    }

    // Only normalize if page looks like a light-paper book page (white > 175) with enough spread
    if white < 175 || white <= black + 45 {
        return (0.0, 1.0);
    }
    let bp = (black as f32 / 255.0).min(0.28);
    let wp = (white as f32 / 255.0).max(0.76);
    (bp, wp)
}

fn brightness_amount(profile: EyeCareProfile) -> u16 {
    u16::from(
        profile
            .brightness_pct
            .clamp(*BRIGHTNESS_RANGE.start(), *BRIGHTNESS_RANGE.end()),
    )
}

/// Applies book-reading auto-levels, anti-erosion ink weight & contrast curve, exact paper/ink
/// surface mapping (preserving diagram/code hues in dark mode), Blue-Light Warmth Shield,
/// Dark-Room Dimmer, luminance sharpening, and brightness directly to an RGBA8 PDF page buffer.
pub fn apply_eye_care_buffer(
    rgba: &mut [u8],
    width: usize,
    height: usize,
    profile: EyeCareProfile,
) {
    if profile.tone != EyeTone::OriginalColors {
        apply_paper_filters(rgba, width, height, profile);
    }
    let brightness_pct = brightness_amount(profile);
    if brightness_pct != u16::from(DEFAULT_BRIGHTNESS) {
        for px in rgba.chunks_exact_mut(4) {
            let rgb = adjust_brightness([px[0], px[1], px[2]], brightness_pct);
            px[..3].copy_from_slice(&rgb);
        }
    }
}

fn apply_paper_filters(rgba: &mut [u8], width: usize, height: usize, profile: EyeCareProfile) {
    let pal = profile.tone.palette();
    let warmth = (profile.warmth_pct.min(75) as f32) / 100.0;
    let dimmer = 1.0 - ((profile.dimmer_pct.min(45) as f32) / 100.0);
    let contrast_norm = (profile.contrast_pct.clamp(-20, 50) as f32) / 100.0;
    let ink_weight = (profile.ink_weight_pct.clamp(75, 160) as f32) / 100.0;

    let (black_pt, white_pt) = if profile.auto_levels {
        estimate_auto_levels(rgba)
    } else {
        (0.0, 1.0)
    };
    let level_span = (white_pt - black_pt).max(0.25);

    let [pr, pg, pb] = pal.paper_rgb;
    let [ir, ig, ib] = pal.ink_rgb;
    let is_amber = profile.tone == EyeTone::AmberNight;
    let is_high_contrast = profile.tone == EyeTone::HighContrast;

    // Anti-erosion ink exponent: >1.0 lifts thin anti-aliased glyph strokes toward crisp solid ink
    // instead of pushing mid-gray stems down toward the background.
    // Dark modes get a subtle extra +0.14 stroke fullness to counter the white-on-black irradiation illusion.
    let dark_stroke_bonus = if pal.is_dark { 0.14 } else { 0.0 };
    let hc_bonus = if is_high_contrast { 0.35 } else { 0.0 };
    let stroke_power =
        (ink_weight + contrast_norm * 0.85 + dark_stroke_bonus + hc_bonus).clamp(0.65, 2.45);

    for px in rgba.chunks_exact_mut(4) {
        let r = px[0] as f32 / 255.0;
        let g = px[1] as f32 / 255.0;
        let b = px[2] as f32 / 255.0;

        let raw_lum = (0.299 * r + 0.587 * g + 0.114 * b).clamp(0.0, 1.0);
        // Chromaticity offsets (0 for black/gray/white text; non-zero for colored diagrams/syntax)
        let dr = r - raw_lum;
        let dg = g - raw_lum;
        let db = b - raw_lum;

        // Auto-levels normalized luminance
        let lum = ((raw_lum - black_pt) / level_span).clamp(0.0, 1.0);

        // Ink density: 0.0 on white paper, 1.0 on solid black text
        let mut ink = (1.0 - lum).clamp(0.0, 1.0);
        // Clean paper threshold removes faint scan/compression haze
        if ink < 0.03 {
            ink = 0.0;
        } else {
            // Anti-erosion ink lift: 1 - (1 - ink)^power strictly deepens glyph strokes
            // while keeping 0.0 -> 0.0 and 1.0 -> 1.0!
            ink = (1.0 - (1.0 - ink).powf(stroke_power)).clamp(0.0, 1.0);
            // Snap dense ink cleanly to crisp maximum readability
            if ink > 0.94 {
                ink = 1.0;
            }
        }

        // Interpolate cleanly between exact paper background and crisp ink color
        let mut nr = pr + (ir - pr) * ink;
        let mut ng = pg + (ig - pg) * ink;
        let mut nb = pb + (ib - pb) * ink;

        // Preserve natural colors in diagrams, charts, and syntax-highlighted code
        // (with optional Calm Colors softening to prevent harsh neon glare for sensitive eyes)
        if !is_amber {
            let calm_mul = if profile.calm_colors { 0.62 } else { 1.0 };
            let chroma_scale = if pal.is_dark {
                if profile.preserve_dark_colors {
                    220.0 * calm_mul
                } else {
                    -180.0 * calm_mul
                }
            } else {
                235.0 * calm_mul
            };
            nr += dr * chroma_scale;
            ng += dg * chroma_scale;
            nb += db * chroma_scale;
        }

        // Optional Blue-Light Warmth Shield (0..75%)
        if warmth > 0.0 {
            nr *= 1.0 + warmth * 0.04;
            ng *= 1.0 - warmth * 0.14;
            nb *= 1.0 - warmth * 0.52;
        }

        // Optional Dark-Room Dimmer (0..45%)
        if profile.dimmer_pct > 0 {
            nr *= dimmer;
            ng *= dimmer;
            nb *= dimmer;
        }

        px[0] = clamp_u8(nr);
        px[1] = clamp_u8(ng);
        px[2] = clamp_u8(nb);
    }

    // Final 1:1 physical-pixel luminance sharpening AFTER tone mapping for razor-sharp letters
    sharpen_luminance_in_place(rgba, width, height, profile.sharpness);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_switches_at_start_hours_and_wraps_at_midnight() {
        let mut schedule = AutoSchedule {
            enabled: true,
            ..AutoSchedule::default()
        };
        for (hour, preset) in [
            (0, PresetChoice::VelvetDark),
            (6, PresetChoice::VelvetDark),
            (7, PresetChoice::MatteSage),
            (18, PresetChoice::MatteSage),
            (19, PresetChoice::VelvetDark),
            (23, PresetChoice::VelvetDark),
        ] {
            assert_eq!(schedule.preset_at(hour), Some(preset));
        }
        schedule.day_start_hour = 20;
        schedule.night_start_hour = 6;
        assert_eq!(schedule.preset_at(0), Some(PresetChoice::MatteSage));
        assert_eq!(schedule.preset_at(6), Some(PresetChoice::VelvetDark));
        assert_eq!(schedule.preset_at(20), Some(PresetChoice::MatteSage));
        schedule.night_start_hour = 20;
        assert_eq!(schedule.preset_at(6), Some(PresetChoice::MatteSage));
        schedule.enabled = false;
        assert_eq!(schedule.preset_at(7), None);
    }

    #[test]
    fn parses_local_hour_and_rejects_invalid_output() {
        assert_eq!(parse_local_hour(b"07\n"), Some(7));
        assert_eq!(parse_local_hour(b"23\n"), Some(23));
        assert_eq!(parse_local_hour(b"24\n"), None);
        assert_eq!(parse_local_hour(b"not an hour"), None);
        assert_eq!(parse_local_hour(&[0xff]), None);
    }

    fn test_profile(tone: EyeTone) -> EyeCareProfile {
        EyeCareProfile {
            tone,
            brightness_pct: DEFAULT_BRIGHTNESS,
            warmth_pct: 0,
            dimmer_pct: 0,
            contrast_pct: 20,
            ink_weight_pct: 122,
            sharpness: Sharpness::Off,
            preserve_dark_colors: true,
            auto_levels: false,
            calm_colors: false,
        }
    }

    #[test]
    fn soft_dark_maps_white_paper_to_dark_slate_and_black_ink_to_crisp_light() {
        let mut buf = [255u8, 255, 255, 255, 0, 0, 0, 255];
        apply_eye_care_buffer(&mut buf, 2, 1, test_profile(EyeTone::SoftDark));
        assert!(buf[0] < 30 && buf[1] < 35 && buf[2] < 45);
        assert!(buf[4] > 220 && buf[5] > 225 && buf[6] > 230);
    }

    #[test]
    fn anti_erosion_curve_deepens_thin_antialiased_glyph_strokes() {
        // Gray anti-aliased thin stem (lum ~ 0.65 -> ink 0.35) should become DARKER on light paper
        let mut thin_stem = [166u8, 166, 166, 255];
        apply_eye_care_buffer(&mut thin_stem, 1, 1, test_profile(EyeTone::Original));
        assert!(
            thin_stem[0] < 150,
            "Expected thin glyph stem to deepen for readability, got {}",
            thin_stem[0]
        );
    }

    #[test]
    fn original_colors_preserves_paper_ink_and_syntax_pixels() {
        let pixels = [255, 255, 255, 255, 17, 17, 17, 255, 83, 21, 183, 255];
        let mut output = pixels;
        let mut profile = test_profile(EyeTone::OriginalColors);
        profile.warmth_pct = 75;
        profile.dimmer_pct = 45;
        profile.sharpness = Sharpness::UltraCrisp;
        apply_eye_care_buffer(&mut output, 3, 1, profile);
        assert_eq!(output, pixels);
        let palette = display_palette(profile, None);
        assert!(palette.is_dark);
        assert_eq!(palette.canvas_bg, EyeTone::GraphiteInk.palette().canvas_bg);
    }

    #[test]
    fn brightness_dims_paper_and_brightens_colors_without_clipping_channels() {
        let mut profile = test_profile(EyeTone::OriginalColors);
        let pixels = [255, 255, 255, 255, 20, 100, 200, 123, 0, 0, 0, 255];
        profile.brightness_pct = 60;
        let mut dimmed = pixels;
        apply_eye_care_buffer(&mut dimmed, 3, 1, profile);
        assert_eq!(dimmed, [153, 153, 153, 255, 12, 60, 120, 123, 0, 0, 0, 255]);

        profile.brightness_pct = 150;
        let mut brightened = pixels;
        apply_eye_care_buffer(&mut brightened, 3, 1, profile);
        assert_eq!(
            brightened,
            [255, 255, 255, 255, 26, 128, 255, 123, 0, 0, 0, 255]
        );
    }

    #[test]
    fn brightness_applies_after_paper_filters_and_to_the_display_palette() {
        let mut profile = test_profile(EyeTone::SageEyeRest);
        let mut paper = [255; 4];
        apply_eye_care_buffer(&mut paper, 1, 1, profile);
        let normal_canvas = display_palette(profile, None).canvas_bg;

        profile.brightness_pct = 50;
        let mut dimmed_paper = [255; 4];
        apply_eye_care_buffer(&mut dimmed_paper, 1, 1, profile);
        for (normal, dimmed) in paper[..3].iter().zip(&dimmed_paper[..3]) {
            assert_eq!(*dimmed, normal.div_ceil(2));
        }
        let dimmed_canvas = display_palette(profile, None).canvas_bg;
        assert_eq!(dimmed_canvas.r(), normal_canvas.r().div_ceil(2));
    }

    #[test]
    fn amber_night_suppresses_blue_channel() {
        let mut black_ink = [0u8, 0, 0, 255];
        apply_eye_care_buffer(&mut black_ink, 1, 1, test_profile(EyeTone::AmberNight));
        assert!(black_ink[0] > black_ink[1]);
        assert!(black_ink[1] > black_ink[2]);
    }

    #[test]
    fn dark_mode_preserves_blue_diagram_hue() {
        let mut blue_diagram = [30u8, 100, 230, 255];
        apply_eye_care_buffer(&mut blue_diagram, 1, 1, test_profile(EyeTone::SoftDark));
        assert!(
            blue_diagram[2] > blue_diagram[0],
            "Blue channel should stay dominant"
        );
    }

    #[test]
    fn warmth_shield_and_dimmer_reduce_blue_and_luminance() {
        let mut white = [255u8, 255, 255, 255];
        let mut prof = test_profile(EyeTone::Original);
        prof.warmth_pct = 50;
        prof.dimmer_pct = 20;
        apply_eye_care_buffer(&mut white, 1, 1, prof);
        assert!(white[0] > white[1]);
        assert!(white[1] > white[2]);
        assert!(white[0] <= 215);
    }

    #[test]
    fn smart_eye_detector_adapts_to_room_brightness_time_and_scan_quality() {
        let day = recommend_best_eye_view(
            Some(13),
            Some(85),
            Some(PageVisualAnalysis {
                is_faded_scan: false,
                has_thin_strokes: false,
                wide_margins: true,
            }),
        );
        assert_eq!(day.tone, EyeTone::SageEyeRest);
        assert_eq!(day.contrast_pct, 0);
        assert_eq!(day.ink_weight_pct, 100);
        assert!(!day.auto_levels);
        assert!(day.recommend_crop_margins);

        let dark_scan = recommend_best_eye_view(
            Some(21),
            Some(22),
            Some(PageVisualAnalysis {
                is_faded_scan: true,
                has_thin_strokes: false,
                wide_margins: false,
            }),
        );
        assert_eq!(dark_scan.tone, EyeTone::VelvetDark);
        assert!(dark_scan.auto_levels);
        assert_eq!(dark_scan.sharpness, Sharpness::Crisp);
    }
}
