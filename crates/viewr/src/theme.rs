//! Appearance selection, color palettes, and the single persisted appearance
//! preference.
//!
//! System appearance still comes from winit. An explicit user choice is stored
//! as one validated word in the platform configuration directory. No image
//! path, window state, or activity history is written with it.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const MAX_PREFERENCE_BYTES: u64 = 32;

/// The resolved appearance presented by the renderer and application chrome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Bright neutral appearance.
    Light,
    /// Low-glare neutral appearance.
    Dark,
    /// Black and phosphor-green terminal-inspired appearance.
    Console,
    /// Operating-system high contrast on a dark theme: white on black.
    HighContrastDark,
    /// Operating-system high contrast on a light theme: black on white.
    HighContrastLight,
}

impl Mode {
    /// Every resolved appearance, so palette checks cannot skip one.
    pub const ALL: [Self; 5] = [
        Self::Light,
        Self::Dark,
        Self::Console,
        Self::HighContrastDark,
        Self::HighContrastLight,
    ];

    /// Stable user-facing name for a resolved appearance.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::Console => "Console",
            Self::HighContrastDark | Self::HighContrastLight => "High Contrast",
        }
    }

    /// Whether this mode uses light chrome and a light window frame.
    #[must_use]
    pub const fn is_light(self) -> bool {
        matches!(self, Self::Light | Self::HighContrastLight)
    }

    /// Convert winit's reported OS theme into a viewr [`Mode`].
    #[must_use]
    pub fn from_winit(theme: winit::window::Theme) -> Self {
        match theme {
            winit::window::Theme::Light => Self::Light,
            winit::window::Theme::Dark => Self::Dark,
        }
    }

    /// Choose a [`Mode`] from an optional OS theme, falling back to dark when
    /// the platform does not report one.
    #[must_use]
    pub fn from_winit_or_dark(theme: Option<winit::window::Theme>) -> Self {
        theme.map_or(Self::Dark, Self::from_winit)
    }
}

/// User-facing appearance preference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preference {
    /// Follow operating-system light or dark appearance.
    #[default]
    System,
    /// Always use the light appearance.
    Light,
    /// Always use the dark appearance.
    Dark,
    /// Use the terminal-inspired console appearance.
    Console,
}

/// Result of loading the optional appearance preference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreferenceLoad {
    /// A validated preference was restored.
    Loaded(Preference),
    /// No preference exists, which is the normal first-launch state.
    Missing,
    /// Unusable saved state was replaced in memory by the safe System default.
    Recovered(PreferenceRecovery),
}

impl PreferenceLoad {
    /// Preference to apply for this launch.
    #[must_use]
    pub const fn preference(self) -> Preference {
        match self {
            Self::Loaded(preference) => preference,
            Self::Missing | Self::Recovered(_) => Preference::System,
        }
    }

    /// Abnormal recovery category, if startup could not use saved state.
    #[must_use]
    pub const fn recovery(self) -> Option<PreferenceRecovery> {
        match self {
            Self::Recovered(recovery) => Some(recovery),
            Self::Loaded(_) | Self::Missing => None,
        }
    }
}

/// Path-private reason that saved appearance state could not be restored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreferenceRecovery {
    /// The bounded content was not a supported appearance word or valid UTF-8.
    Invalid,
    /// The saved value exceeded the fixed read contract.
    Oversized,
    /// The preference existed but could not be opened, inspected, or read.
    Unreadable,
    /// The platform did not provide a configuration directory.
    ConfigurationUnavailable,
}

impl PreferenceRecovery {
    /// Stable path-free label for explicitly enabled diagnostics.
    #[must_use]
    pub const fn diagnostic_name(self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::Oversized => "oversized",
            Self::Unreadable => "unreadable",
            Self::ConfigurationUnavailable => "configuration-unavailable",
        }
    }

    /// Concise recovery status shown after the first window is ready.
    #[must_use]
    pub const fn notice(self) -> &'static str {
        match self {
            Self::Invalid | Self::Oversized | Self::Unreadable | Self::ConfigurationUnavailable => {
                "Could not restore saved appearance. Using System."
            }
        }
    }
}

/// Path-private phase in which an explicit appearance save failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreferenceSaveError {
    /// The platform did not provide a configuration directory or usable path.
    ConfigurationUnavailable,
    /// The containing configuration directory could not be prepared.
    DirectoryUnavailable,
    /// A same-directory temporary file could not be created.
    TemporaryFileUnavailable,
    /// The complete preference word could not be written.
    WriteFailed,
    /// The completed temporary file could not be synchronized.
    SyncFailed,
    /// The synchronized temporary file could not atomically replace the preference.
    ReplaceFailed,
}

impl PreferenceSaveError {
    /// Stable path-free label for explicitly enabled diagnostics.
    #[must_use]
    pub const fn diagnostic_name(self) -> &'static str {
        match self {
            Self::ConfigurationUnavailable => "configuration-unavailable",
            Self::DirectoryUnavailable => "directory-unavailable",
            Self::TemporaryFileUnavailable => "temporary-file-unavailable",
            Self::WriteFailed => "write-failed",
            Self::SyncFailed => "sync-failed",
            Self::ReplaceFailed => "replace-failed",
        }
    }
}

/// Path-free toast when appearance was applied for the session but not remembered.
#[must_use]
pub(crate) const fn appearance_save_failure_message() -> &'static str {
    "Appearance changed for this session but could not be remembered. Check local configuration storage, then choose it again."
}

impl Preference {
    /// Every supported appearance choice, in menu order.
    pub const ALL: [Self; 4] = [Self::System, Self::Light, Self::Dark, Self::Console];

    /// Stable title shown before the outcome description.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::Console => "Console",
        }
    }

    /// Concrete chooser copy for the visible effect of this preference.
    #[must_use]
    pub fn description(self, current_system_mode: Option<Mode>) -> String {
        match self {
            Self::System => match current_system_mode {
                Some(
                    mode @ (Mode::Light
                    | Mode::Dark
                    | Mode::HighContrastDark
                    | Mode::HighContrastLight),
                ) => {
                    format!("Follows your operating system. Currently {}.", mode.name())
                }
                Some(Mode::Console) | None => {
                    "Follows your operating system's Light or Dark setting.".to_owned()
                }
            },
            Self::Light => {
                "Bright neutral chrome, light window frame, soft-white canvas.".to_owned()
            }
            Self::Dark => {
                "Low-glare charcoal chrome, dark window frame, deep-ink canvas.".to_owned()
            }
            Self::Console => {
                "Green-screen look, near-black canvas, phosphor-green chrome, monospaced type."
                    .to_owned()
            }
        }
    }

    /// Full semantic label used by assistive technology and native automation.
    #[must_use]
    pub fn accessible_label(self, current_system_mode: Option<Mode>) -> String {
        format!("{}: {}", self.name(), self.description(current_system_mode))
    }

    /// Native window-decoration override. System leaves the platform in
    /// control; Console uses dark decorations around its black chrome.
    #[must_use]
    pub const fn window_theme(self) -> Option<winit::window::Theme> {
        match self {
            Self::System => None,
            Self::Light => Some(winit::window::Theme::Light),
            Self::Dark | Self::Console => Some(winit::window::Theme::Dark),
        }
    }

    /// Resolve this preference against the currently reported OS theme and
    /// the operating system's high-contrast setting.
    ///
    /// High contrast applies while the preference follows the system. An
    /// explicit Light, Dark, or Console choice stays the user's choice.
    #[must_use]
    pub fn resolve(self, system_theme: Option<winit::window::Theme>, high_contrast: bool) -> Mode {
        match self {
            Self::System if high_contrast => match system_theme {
                Some(winit::window::Theme::Light) => Mode::HighContrastLight,
                Some(winit::window::Theme::Dark) | None => Mode::HighContrastDark,
            },
            Self::System => Mode::from_winit_or_dark(system_theme),
            Self::Light => Mode::Light,
            Self::Dark => Mode::Dark,
            Self::Console => Mode::Console,
        }
    }

    /// Stable lower-case value used by the local preference file.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Console => "console",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "system" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            "console" => Some(Self::Console),
            _ => None,
        }
    }
}

/// GPU background palette. Channels are sRGB values in `0.0..=1.0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// The window background shown behind and around images.
    pub background: [f64; 4],
}

/// UI colors used consistently by standard widgets and custom painting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChromePalette {
    /// Active and affirmative state color.
    pub accent: [u8; 4],
    /// Text color placed on an accent-filled control.
    pub accent_ink: [u8; 4],
    /// Primary text.
    pub text: [u8; 4],
    /// Secondary text that still meets the AA contrast floor.
    pub muted: [u8; 4],
    /// Primary panel surface.
    pub panel: [u8; 4],
    /// Raised and hovered surface.
    pub raised: [u8; 4],
    /// Pressed surface.
    pub active: [u8; 4],
    /// Panel and control outline.
    pub border: [u8; 4],
}

/// Return the image-background palette for a resolved mode.
#[must_use]
pub fn palette_for(mode: Mode) -> Palette {
    match mode {
        Mode::Dark => Palette {
            background: [11.0 / 255.0, 14.0 / 255.0, 20.0 / 255.0, 1.0],
        },
        Mode::Light => Palette {
            background: [244.0 / 255.0, 245.0 / 255.0, 247.0 / 255.0, 1.0],
        },
        Mode::Console => Palette {
            background: [1.0 / 255.0, 5.0 / 255.0, 2.0 / 255.0, 1.0],
        },
        Mode::HighContrastDark => Palette {
            background: [0.0, 0.0, 0.0, 1.0],
        },
        Mode::HighContrastLight => Palette {
            background: [1.0, 1.0, 1.0, 1.0],
        },
    }
}

/// Session-only image background. This is not a persisted preference.
///
/// Solid choices are explicit sRGB colors. Checkerboard is not a sentinel
/// color: the letterbox keeps the theme clear color, and the pattern is drawn
/// only under the image rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageBackground {
    /// Resolved appearance canvas.
    #[default]
    ThemeDefault,
    /// Explicit black inspection background.
    Black,
    /// Explicit neutral-gray inspection background.
    NeutralGray,
    /// Explicit white inspection background.
    White,
    /// Screen-space checkerboard under the image only.
    Checkerboard,
}

impl ImageBackground {
    /// Menu order. Checkerboard follows White.
    pub const ALL: [Self; 5] = [
        Self::ThemeDefault,
        Self::Black,
        Self::NeutralGray,
        Self::White,
        Self::Checkerboard,
    ];

    /// Solid sRGB clear color, or `None` when the theme canvas stays in place.
    #[must_use]
    pub const fn solid_srgb(self) -> Option<[f64; 4]> {
        match self {
            Self::ThemeDefault | Self::Checkerboard => None,
            Self::Black => Some([0.0, 0.0, 0.0, 1.0]),
            Self::NeutralGray => Some([0.2, 0.2, 0.2, 1.0]),
            Self::White => Some([1.0, 1.0, 1.0, 1.0]),
        }
    }

    /// Whether the image rectangle should show the checkerboard.
    #[must_use]
    pub const fn is_checkerboard(self) -> bool {
        matches!(self, Self::Checkerboard)
    }
}

/// Logical pixels along one checkerboard cell. Image zoom does not scale it.
pub const CHECKERBOARD_CELL_LOGICAL_PX: f64 = 8.0;

/// One checkerboard pair. Channels are sRGB bytes, not the accent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checkerboard {
    /// Darker cell.
    pub dark: [u8; 3],
    /// Lighter cell.
    pub light: [u8; 3],
}

impl Checkerboard {
    /// Opaque sRGB channels in `0.0..=1.0` for the clear-color conversion.
    #[must_use]
    pub fn srgb(self) -> ([f64; 4], [f64; 4]) {
        (srgb_byte_color(self.dark), srgb_byte_color(self.light))
    }
}

/// Checker colors for a resolved appearance.
///
/// High contrast uses two neutrals close to its canvas. It does not use the
/// accent yellow or blue.
#[must_use]
pub const fn checkerboard_for(mode: Mode) -> Checkerboard {
    match mode {
        Mode::Dark => Checkerboard {
            dark: [0x1A, 0x1D, 0x24],
            light: [0x23, 0x27, 0x31],
        },
        Mode::Light => Checkerboard {
            dark: [0xE6, 0xE8, 0xEC],
            light: [0xF4, 0xF5, 0xF7],
        },
        Mode::Console => Checkerboard {
            dark: [0x05, 0x10, 0x0A],
            light: [0x0B, 0x1A, 0x10],
        },
        Mode::HighContrastDark => Checkerboard {
            dark: [0x0A, 0x0A, 0x0A],
            light: [0x1C, 0x1C, 0x1C],
        },
        Mode::HighContrastLight => Checkerboard {
            dark: [0xE6, 0xE6, 0xE6],
            light: [0xF7, 0xF7, 0xF7],
        },
    }
}

/// Physical pixels per checker cell. `ui_scale_factor` is physical pixels per
/// logical pixel. The result is at least one physical pixel.
#[must_use]
pub fn checkerboard_cell_px(ui_scale_factor: f64) -> f32 {
    let pixels = (CHECKERBOARD_CELL_LOGICAL_PX * ui_scale_factor).max(1.0);
    #[allow(clippy::cast_possible_truncation)]
    {
        pixels as f32
    }
}

const fn srgb_byte_color(rgb: [u8; 3]) -> [f64; 4] {
    [
        rgb[0] as f64 / 255.0,
        rgb[1] as f64 / 255.0,
        rgb[2] as f64 / 255.0,
        1.0,
    ]
}

/// Return the complete chrome palette for a resolved mode.
#[must_use]
pub const fn chrome_palette_for(mode: Mode) -> ChromePalette {
    match mode {
        Mode::Dark => ChromePalette {
            accent: [0xF7, 0xA8, 0x45, 0xFF],
            accent_ink: [0x0B, 0x0E, 0x14, 0xFF],
            text: [0xE8, 0xED, 0xF3, 0xFF],
            muted: [0xB8, 0xC0, 0xCC, 0xFF],
            panel: [0x0F, 0x13, 0x1A, 0xFF],
            raised: [0x1A, 0x20, 0x2A, 0xFF],
            active: [0x25, 0x2D, 0x39, 0xFF],
            border: [0x2B, 0x33, 0x40, 0xFF],
        },
        Mode::Light => ChromePalette {
            accent: [0x98, 0x48, 0x00, 0xFF],
            accent_ink: [0xFF, 0xFF, 0xFF, 0xFF],
            text: [0x16, 0x1A, 0x20, 0xFF],
            muted: [0x4F, 0x59, 0x65, 0xFF],
            panel: [0xF7, 0xF8, 0xFA, 0xFF],
            raised: [0xE7, 0xEB, 0xF0, 0xFF],
            active: [0xD7, 0xDE, 0xE7, 0xFF],
            border: [0xB8, 0xC1, 0xCC, 0xFF],
        },
        Mode::Console => ChromePalette {
            accent: [0x7C, 0xC9, 0x91, 0xFF],
            accent_ink: [0x00, 0x15, 0x04, 0xFF],
            text: [0xAD, 0xD8, 0xB7, 0xFF],
            muted: [0x78, 0xB9, 0x82, 0xFF],
            panel: [0x03, 0x08, 0x04, 0xFF],
            raised: [0x0B, 0x1B, 0x0F, 0xFF],
            active: [0x12, 0x35, 0x1A, 0xFF],
            border: [0x23, 0x60, 0x2F, 0xFF],
        },
        // High-contrast palettes keep every text pairing at WCAG AAA (7:1) and
        // draw full-strength outlines, so controls do not rely on subtle fills.
        Mode::HighContrastDark => ChromePalette {
            accent: [0xFF, 0xFF, 0x00, 0xFF],
            accent_ink: [0x00, 0x00, 0x00, 0xFF],
            text: [0xFF, 0xFF, 0xFF, 0xFF],
            muted: [0xE0, 0xE0, 0xE0, 0xFF],
            panel: [0x00, 0x00, 0x00, 0xFF],
            raised: [0x1C, 0x1C, 0x1C, 0xFF],
            active: [0x33, 0x33, 0x33, 0xFF],
            border: [0xFF, 0xFF, 0xFF, 0xFF],
        },
        Mode::HighContrastLight => ChromePalette {
            accent: [0x00, 0x00, 0x9F, 0xFF],
            accent_ink: [0xFF, 0xFF, 0xFF, 0xFF],
            text: [0x00, 0x00, 0x00, 0xFF],
            muted: [0x26, 0x26, 0x26, 0xFF],
            panel: [0xFF, 0xFF, 0xFF, 0xFF],
            raised: [0xE6, 0xE6, 0xE6, 0xFF],
            active: [0xCC, 0xCC, 0xCC, 0xFF],
            border: [0x00, 0x00, 0x00, 0xFF],
        },
    }
}

/// Load the one-word appearance preference without rewriting unusable state.
///
/// Missing state is a quiet normal default. Unreadable, oversized, invalid, or
/// unavailable state is classified and safely resolves to [`Preference::System`].
#[must_use]
pub fn load_preference() -> PreferenceLoad {
    load_preference_from_path(preference_path().as_deref())
}

/// Persist one appearance word in the platform configuration directory.
///
/// # Errors
/// Returns a path-private phase category if no configuration directory is
/// available or the directory or file cannot be written, synced, or replaced.
pub fn save_preference(preference: Preference) -> Result<(), PreferenceSaveError> {
    let path = preference_path().ok_or(PreferenceSaveError::ConfigurationUnavailable)?;
    save_preference_to(&path, preference)
}

fn load_preference_from_path(path: Option<&Path>) -> PreferenceLoad {
    path.map_or(
        PreferenceLoad::Recovered(PreferenceRecovery::ConfigurationUnavailable),
        load_preference_from,
    )
}

fn load_preference_from(path: &Path) -> PreferenceLoad {
    let file = match crate::fs::open_file_no_atime(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return PreferenceLoad::Missing,
        Err(_) => return PreferenceLoad::Recovered(PreferenceRecovery::Unreadable),
    };
    let Ok(metadata) = file.metadata() else {
        return PreferenceLoad::Recovered(PreferenceRecovery::Unreadable);
    };
    if !metadata.is_file() {
        return PreferenceLoad::Recovered(PreferenceRecovery::Unreadable);
    }
    let length = metadata.len();
    if length > MAX_PREFERENCE_BYTES {
        return PreferenceLoad::Recovered(PreferenceRecovery::Oversized);
    }
    let mut bytes = Vec::with_capacity(length as usize);
    if file
        .take(MAX_PREFERENCE_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return PreferenceLoad::Recovered(PreferenceRecovery::Unreadable);
    }
    if bytes.len() as u64 > MAX_PREFERENCE_BYTES {
        return PreferenceLoad::Recovered(PreferenceRecovery::Oversized);
    }
    let Ok(value) = std::str::from_utf8(&bytes) else {
        return PreferenceLoad::Recovered(PreferenceRecovery::Invalid);
    };
    Preference::parse(value).map_or(
        PreferenceLoad::Recovered(PreferenceRecovery::Invalid),
        PreferenceLoad::Loaded,
    )
}

fn save_preference_to(path: &Path, preference: Preference) -> Result<(), PreferenceSaveError> {
    let parent = path
        .parent()
        .ok_or(PreferenceSaveError::ConfigurationUnavailable)?;
    fs::create_dir_all(parent).map_err(|_| PreferenceSaveError::DirectoryUnavailable)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)
        .map_err(|_| PreferenceSaveError::TemporaryFileUnavailable)?;
    temporary
        .write_all(format!("{}\n", preference.as_str()).as_bytes())
        .map_err(|_| PreferenceSaveError::WriteFailed)?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|_| PreferenceSaveError::SyncFailed)?;
    temporary
        .persist(path)
        .map_err(|_| PreferenceSaveError::ReplaceFailed)?;
    Ok(())
}

fn preference_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        return std::env::var_os("APPDATA")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .map(|path| path.join("viewr").join("appearance"));
    }
    #[cfg(target_os = "macos")]
    {
        return std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .map(|path| {
                path.join("Library")
                    .join("Application Support")
                    .join("viewr")
                    .join("appearance")
            });
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(path) = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
        {
            return Some(path.join("viewr").join("appearance"));
        }
        return std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .map(|path| path.join(".config").join("viewr").join("appearance"));
    }
    #[allow(unreachable_code)]
    None
}

#[cfg(test)]
mod tests {
    use super::{
        ImageBackground, Mode, Preference, PreferenceLoad, PreferenceRecovery, PreferenceSaveError,
        appearance_save_failure_message, checkerboard_cell_px, checkerboard_for,
        chrome_palette_for, load_preference_from, load_preference_from_path, palette_for,
        save_preference_to,
    };

    #[test]
    fn dark_and_console_are_darker_than_light() {
        let sum = |color: [f64; 4]| color[0] + color[1] + color[2];
        assert!(sum(palette_for(Mode::Dark).background) < sum(palette_for(Mode::Light).background));
        assert!(
            sum(palette_for(Mode::Console).background) < sum(palette_for(Mode::Light).background)
        );
    }

    #[test]
    fn palettes_are_opaque() {
        for mode in [Mode::Light, Mode::Dark, Mode::Console] {
            assert!((palette_for(mode).background[3] - 1.0).abs() < f64::EPSILON);
            let chrome = chrome_palette_for(mode);
            for color in [
                chrome.accent,
                chrome.accent_ink,
                chrome.text,
                chrome.muted,
                chrome.panel,
                chrome.raised,
                chrome.active,
                chrome.border,
            ] {
                assert_eq!(color[3], 255);
            }
        }
    }

    #[test]
    fn maps_and_resolves_winit_theme() {
        use winit::window::Theme;
        assert_eq!(Mode::from_winit(Theme::Light), Mode::Light);
        assert_eq!(Mode::from_winit(Theme::Dark), Mode::Dark);
        assert_eq!(
            Preference::System.resolve(Some(Theme::Light), false),
            Mode::Light
        );
        assert_eq!(
            Preference::Dark.resolve(Some(Theme::Light), false),
            Mode::Dark
        );
        assert_eq!(Preference::Console.resolve(None, false), Mode::Console);
        assert_eq!(Preference::System.window_theme(), None);
        assert_eq!(Preference::Light.window_theme(), Some(Theme::Light));
        assert_eq!(Preference::Console.window_theme(), Some(Theme::Dark));
    }

    #[test]
    fn system_falls_back_to_dark_when_unknown() {
        assert_eq!(Mode::from_winit_or_dark(None), Mode::Dark);
        assert_eq!(Preference::System.resolve(None, false), Mode::Dark);
    }

    #[test]
    fn system_high_contrast_follows_the_os_theme_and_explicit_choices_stay() {
        use winit::window::Theme;
        assert_eq!(
            Preference::System.resolve(Some(Theme::Dark), true),
            Mode::HighContrastDark
        );
        assert_eq!(
            Preference::System.resolve(Some(Theme::Light), true),
            Mode::HighContrastLight
        );
        assert_eq!(
            Preference::System.resolve(None, true),
            Mode::HighContrastDark
        );
        for (preference, mode) in [
            (Preference::Light, Mode::Light),
            (Preference::Dark, Mode::Dark),
            (Preference::Console, Mode::Console),
        ] {
            assert_eq!(preference.resolve(Some(Theme::Dark), true), mode);
        }
        assert!(Mode::HighContrastLight.is_light() && Mode::Light.is_light());
        assert!(!Mode::HighContrastDark.is_light() && !Mode::Console.is_light());
        assert_eq!(
            chrome_palette_for(Mode::HighContrastDark).panel,
            [0, 0, 0, 0xFF]
        );
        assert_eq!(
            chrome_palette_for(Mode::HighContrastLight).panel,
            [0xFF, 0xFF, 0xFF, 0xFF]
        );
    }

    #[test]
    fn image_backgrounds_keep_checkerboard_out_of_the_solid_colors() {
        assert_eq!(ImageBackground::default(), ImageBackground::ThemeDefault);
        assert_eq!(
            ImageBackground::ALL,
            [
                ImageBackground::ThemeDefault,
                ImageBackground::Black,
                ImageBackground::NeutralGray,
                ImageBackground::White,
                ImageBackground::Checkerboard,
            ]
        );
        assert_eq!(ImageBackground::ThemeDefault.solid_srgb(), None);
        assert_eq!(ImageBackground::Checkerboard.solid_srgb(), None);
        assert!(ImageBackground::Checkerboard.is_checkerboard());
        assert!(!ImageBackground::White.is_checkerboard());
        assert_eq!(
            ImageBackground::Black.solid_srgb(),
            Some([0.0, 0.0, 0.0, 1.0])
        );
        assert_eq!(
            ImageBackground::NeutralGray.solid_srgb(),
            Some([0.2, 0.2, 0.2, 1.0])
        );
        assert_eq!(
            ImageBackground::White.solid_srgb(),
            Some([1.0, 1.0, 1.0, 1.0])
        );
    }

    #[test]
    fn checkerboard_colors_match_the_specified_pairs() {
        assert_eq!(
            checkerboard_for(Mode::Dark),
            super::Checkerboard {
                dark: [0x1A, 0x1D, 0x24],
                light: [0x23, 0x27, 0x31],
            }
        );
        assert_eq!(
            checkerboard_for(Mode::Light),
            super::Checkerboard {
                dark: [0xE6, 0xE8, 0xEC],
                light: [0xF4, 0xF5, 0xF7],
            }
        );
        assert_eq!(
            checkerboard_for(Mode::Console),
            super::Checkerboard {
                dark: [0x05, 0x10, 0x0A],
                light: [0x0B, 0x1A, 0x10],
            }
        );
        for mode in Mode::ALL {
            let checker = checkerboard_for(mode);
            assert_ne!(checker.dark, checker.light, "{mode:?}");
            let (dark, light) = checker.srgb();
            assert_eq!(dark[3].to_bits(), 1.0_f64.to_bits());
            assert_eq!(light[3].to_bits(), 1.0_f64.to_bits());
        }
    }

    #[test]
    fn high_contrast_checkerboard_stays_near_the_canvas_and_off_the_accent() {
        for mode in [Mode::HighContrastDark, Mode::HighContrastLight] {
            let checker = checkerboard_for(mode);
            let accent = chrome_palette_for(mode).accent;
            let canvas = palette_for(mode).background.map(|channel| {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                {
                    (channel * 255.0).round() as u8
                }
            });
            for color in [checker.dark, checker.light] {
                assert_ne!(color, [accent[0], accent[1], accent[2]], "{mode:?}");
                for (channel, canvas_channel) in color.into_iter().zip(canvas) {
                    assert!(
                        channel.abs_diff(canvas_channel) <= 48,
                        "{mode:?} checker {color:?} is far from canvas {canvas:?}"
                    );
                }
            }
        }
        assert_eq!(
            checkerboard_for(Mode::HighContrastDark).light,
            [0x1C, 0x1C, 0x1C]
        );
        assert_eq!(
            checkerboard_for(Mode::HighContrastLight).dark,
            [0xE6, 0xE6, 0xE6]
        );
    }

    #[test]
    fn checkerboard_cell_is_eight_logical_pixels_and_ignores_image_zoom() {
        assert_eq!(checkerboard_cell_px(1.0).to_bits(), 8.0_f32.to_bits());
        assert_eq!(checkerboard_cell_px(2.0).to_bits(), 16.0_f32.to_bits());
        assert_eq!(checkerboard_cell_px(1.5).to_bits(), 12.0_f32.to_bits());
        assert_eq!(checkerboard_cell_px(0.0).to_bits(), 1.0_f32.to_bits());
        assert_eq!(checkerboard_cell_px(-3.0).to_bits(), 1.0_f32.to_bits());
    }

    #[test]
    fn every_mode_is_listed_in_all() {
        for mode in Mode::ALL {
            // Adding a mode breaks this match until it is also added to ALL.
            match mode {
                Mode::Light
                | Mode::Dark
                | Mode::Console
                | Mode::HighContrastDark
                | Mode::HighContrastLight => {}
            }
        }
        assert_eq!(Mode::ALL.len(), 5);
    }

    #[test]
    fn appearance_choices_describe_their_actual_outcomes() {
        assert_eq!(
            Preference::ALL,
            [
                Preference::System,
                Preference::Light,
                Preference::Dark,
                Preference::Console,
            ]
        );
        assert_eq!(
            Preference::System.accessible_label(Some(Mode::Light)),
            "System: Follows your operating system. Currently Light."
        );
        assert_eq!(
            Preference::System.accessible_label(Some(Mode::Dark)),
            "System: Follows your operating system. Currently Dark."
        );
        assert_eq!(
            Preference::Light.accessible_label(None),
            "Light: Bright neutral chrome, light window frame, soft-white canvas."
        );
        assert_eq!(
            Preference::Dark.accessible_label(None),
            "Dark: Low-glare charcoal chrome, dark window frame, deep-ink canvas."
        );
        assert_eq!(
            Preference::Console.accessible_label(None),
            "Console: Green-screen look, near-black canvas, phosphor-green chrome, monospaced type."
        );
        assert_eq!(
            Preference::System.accessible_label(None),
            "System: Follows your operating system's Light or Dark setting."
        );
        assert_eq!(
            Preference::System.accessible_label(Some(Mode::Console)),
            "System: Follows your operating system's Light or Dark setting."
        );
    }

    #[test]
    fn preference_round_trips_and_classifies_unusable_state() {
        let workspace = crate::ephemeral::TempWorkspace::new("appearance").unwrap();
        let path = workspace.path().join("nested").join("appearance");
        assert_eq!(load_preference_from(&path), PreferenceLoad::Missing);
        assert_eq!(PreferenceLoad::Missing.preference(), Preference::System);
        assert_eq!(PreferenceLoad::Missing.recovery(), None);
        assert_eq!(
            load_preference_from_path(None),
            PreferenceLoad::Recovered(PreferenceRecovery::ConfigurationUnavailable)
        );
        for preference in [
            Preference::System,
            Preference::Light,
            Preference::Dark,
            Preference::Console,
        ] {
            save_preference_to(&path, preference).unwrap();
            assert_eq!(
                load_preference_from(&path),
                PreferenceLoad::Loaded(preference)
            );
            let entries = std::fs::read_dir(path.parent().unwrap())
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert_eq!(entries.len(), 1, "successful persistence left a temp file");
            assert_eq!(entries[0].path(), path);
        }
        std::fs::write(&path, "not-a-theme\n").unwrap();
        assert_eq!(
            load_preference_from(&path),
            PreferenceLoad::Recovered(PreferenceRecovery::Invalid)
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not-a-theme\n");
        save_preference_to(&path, Preference::Console).unwrap();
        assert_eq!(
            load_preference_from(&path),
            PreferenceLoad::Loaded(Preference::Console)
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "console\n");
        std::fs::write(&path, [0xFF, 0xFE]).unwrap();
        assert_eq!(
            load_preference_from(&path),
            PreferenceLoad::Recovered(PreferenceRecovery::Invalid)
        );
        std::fs::write(&path, "x".repeat(64)).unwrap();
        assert_eq!(
            load_preference_from(&path),
            PreferenceLoad::Recovered(PreferenceRecovery::Oversized)
        );
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert_eq!(
            load_preference_from(&path),
            PreferenceLoad::Recovered(PreferenceRecovery::Unreadable)
        );
    }

    #[test]
    fn recovery_copy_and_categories_are_fixed_and_path_private() {
        let recoveries = [
            (PreferenceRecovery::Invalid, "invalid"),
            (PreferenceRecovery::Oversized, "oversized"),
            (PreferenceRecovery::Unreadable, "unreadable"),
            (
                PreferenceRecovery::ConfigurationUnavailable,
                "configuration-unavailable",
            ),
        ];
        for (recovery, category) in recoveries {
            let load = PreferenceLoad::Recovered(recovery);
            assert_eq!(load.preference(), Preference::System);
            assert_eq!(load.recovery(), Some(recovery));
            assert_eq!(recovery.diagnostic_name(), category);
            assert_eq!(
                recovery.notice(),
                "Could not restore saved appearance. Using System."
            );
            assert!(
                !recovery
                    .diagnostic_name()
                    .chars()
                    .any(|character| matches!(character, '/' | '\\' | '\n' | '\r'))
            );
        }
    }

    #[test]
    fn save_failure_categories_are_fixed_and_path_private() {
        let failures = [
            (
                PreferenceSaveError::ConfigurationUnavailable,
                "configuration-unavailable",
            ),
            (
                PreferenceSaveError::DirectoryUnavailable,
                "directory-unavailable",
            ),
            (
                PreferenceSaveError::TemporaryFileUnavailable,
                "temporary-file-unavailable",
            ),
            (PreferenceSaveError::WriteFailed, "write-failed"),
            (PreferenceSaveError::SyncFailed, "sync-failed"),
            (PreferenceSaveError::ReplaceFailed, "replace-failed"),
        ];
        for (failure, category) in failures {
            assert_eq!(failure.diagnostic_name(), category);
            assert!(
                !failure
                    .diagnostic_name()
                    .chars()
                    .any(|character| matches!(character, '/' | '\\' | '\n' | '\r'))
            );
        }
    }

    #[test]
    fn appearance_save_failure_copy_is_fixed_and_path_private() {
        let message = appearance_save_failure_message();
        assert_eq!(
            message,
            "Appearance changed for this session but could not be remembered. Check local configuration storage, then choose it again."
        );
        for private_fragment in ["C:\\Users\\private", "/home/private", "access denied"] {
            assert!(!message.contains(private_fragment));
        }
    }
}
