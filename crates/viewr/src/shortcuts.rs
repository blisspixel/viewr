//! Covered first-run and Help shortcut copy.
//!
//! About, the empty state, and the product-quality matrix quote this catalog
//! instead of a truncated one-line summary. Every source string here is an
//! English catalog key, and `every_visible_string_is_cataloged` keeps it that
//! way, so the surface a first-time user reads is translated rather than
//! falling back to English one string at a time.

use crate::locale::{Language, tr};

/// Top-level menus in menu-bar order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TopMenu {
    File,
    Edit,
    View,
    Tools,
    Help,
}

impl TopMenu {
    /// Every top-level menu in menu-bar order.
    pub(crate) const ALL: [Self; 5] = [Self::File, Self::Edit, Self::View, Self::Tools, Self::Help];

    /// Cataloged English title.
    #[must_use]
    pub(crate) fn source(self) -> &'static str {
        match self {
            Self::File => tr!("File"),
            Self::Edit => tr!("Edit"),
            Self::View => tr!("View"),
            Self::Tools => tr!("Tools"),
            Self::Help => tr!("Help"),
        }
    }
}

/// Alt access letters for the top-level menus in `language`.
///
/// Each menu takes the first ASCII letter of its visible title that no earlier
/// menu has taken, so every letter is unique and belongs to the name the user
/// reads. Letters are lowercase. A title with no free letter gets none.
#[must_use]
pub(crate) fn menu_access_keys(language: Language) -> Vec<(TopMenu, char)> {
    let mut taken = Vec::new();
    TopMenu::ALL
        .into_iter()
        .filter_map(|menu| {
            let letter = language
                .text(menu.source())
                .chars()
                .filter(char::is_ascii_alphabetic)
                .map(|letter| letter.to_ascii_lowercase())
                .find(|letter| !taken.contains(letter))?;
            taken.push(letter);
            Some((menu, letter))
        })
        .collect()
}

/// How the empty-state card should speak.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EmptyStateCopy {
    /// Heading: open, opening, or could-not-open.
    pub heading: String,
    /// Scope, busy, or bounded error description.
    pub description: String,
    /// Whether Retry belongs on the card.
    pub show_retry: bool,
}

/// One Help shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShortcutSpec {
    /// Key text. `{primary}` is replaced with Ctrl or Cmd. Empty for mouse gestures.
    pub keys: &'static str,
    /// What the keys do.
    pub action: &'static str,
}

/// Named group shown in About.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShortcutGroup {
    /// Group heading.
    pub heading: &'static str,
    /// Shortcuts in this group.
    pub items: &'static [ShortcutSpec],
}

/// First-run card copy when no file is selected.
pub(crate) const FIRST_RUN_SCOPE: &str = "Open File, Open Folder, or drop a file or folder. A dropped file also browses its folder when access allows. Open Folder selects the folder for this session.";
/// Shown while the first decode of a launch or retry is in progress.
pub(crate) const OPENING_DESCRIPTION: &str = "Decoding locally while the window stays responsive.";
/// Heading template while the first decode is in progress.
const OPENING_HEADING: &str = "Opening {subject}";
/// Heading template after a failed open.
const FAILED_HEADING: &str = "Could not open {subject}";
/// Heading with nothing selected.
const EMPTY_HEADING: &str = "Open an image";
/// Heading while opening a file whose name is not known.
const OPENING_UNNAMED_HEADING: &str = "Opening the image";
/// Heading after a failed open of a file whose name is not known.
const FAILED_UNNAMED_HEADING: &str = "Could not open the image";
/// Retry control name after a failed open.
const RETRY_HEADING: &str = "Retry opening {subject}";
/// Retry control name when the file name is not known.
const RETRY_UNNAMED_HEADING: &str = "Retry opening the image";
const MAX_EMPTY_ERROR_CHARS: usize = 160;

/// Help catalog. Keys match the event-loop shortcuts, including page step.
pub(crate) const ABOUT_SHORTCUT_GROUPS: &[ShortcutGroup] = &[
    ShortcutGroup {
        heading: "Open",
        items: &[
            ShortcutSpec {
                keys: "O / {primary}+O",
                action: "Open file",
            },
            ShortcutSpec {
                keys: "{primary}+Shift+O",
                action: "Open folder",
            },
            ShortcutSpec {
                keys: "{primary}+V",
                action: "Paste path or image",
            },
            ShortcutSpec {
                keys: "{primary}+Shift+S",
                action: "Save As",
            },
            ShortcutSpec {
                keys: "{primary}+P",
                action: "Print",
            },
            ShortcutSpec {
                keys: "{primary}+Q",
                action: "Exit",
            },
            ShortcutSpec {
                keys: "F10",
                action: "Open the File menu",
            },
        ],
    },
    ShortcutGroup {
        heading: "Browse",
        items: &[
            ShortcutSpec {
                keys: "Left / Right",
                action: "Previous / next image",
            },
            ShortcutSpec {
                keys: "Home / End",
                action: "First / last image",
            },
            ShortcutSpec {
                keys: "Page Up / Page Down",
                action: "Previous / next image or collage group",
            },
            ShortcutSpec {
                keys: "[ / ]",
                action: "Previous / next page or frame",
            },
            ShortcutSpec {
                keys: "F5",
                action: "Reload file",
            },
        ],
    },
    ShortcutGroup {
        heading: "View",
        items: &[
            ShortcutSpec {
                keys: "Space",
                action: "Fit; hold to pan",
            },
            ShortcutSpec {
                keys: "{primary}+0",
                action: "Fit",
            },
            ShortcutSpec {
                keys: "{primary}+1",
                action: "Actual size",
            },
            ShortcutSpec {
                keys: "+ / -",
                action: "Zoom",
            },
            ShortcutSpec {
                keys: "F / F11",
                action: "Fullscreen",
            },
            ShortcutSpec {
                keys: "Up / Shift+G",
                action: "Full-image collage",
            },
            ShortcutSpec {
                keys: "Shift+C",
                action: "Two-up compare",
            },
            ShortcutSpec {
                keys: "Tab",
                action: "Switch compared photo",
            },
            ShortcutSpec {
                keys: "Down / Enter",
                action: "Open selected collage or compare photo",
            },
            ShortcutSpec {
                keys: "Esc",
                action: "Leave tool, compare, collage, or fullscreen",
            },
            ShortcutSpec {
                keys: "T G I",
                action: "Panels",
            },
            ShortcutSpec {
                keys: "K / Shift+K",
                action: "Cycle / flip composition guide",
            },
            ShortcutSpec {
                keys: "E",
                action: "Toggle exposure clipping overlay",
            },
            ShortcutSpec {
                keys: "P",
                action: "Toggle focus peaking",
            },
            ShortcutSpec {
                keys: "Z",
                action: "Hold for 100% loupe",
            },
        ],
    },
    ShortcutGroup {
        heading: "Edit",
        items: &[
            ShortcutSpec {
                keys: "{primary}+C",
                action: "Copy image",
            },
            ShortcutSpec {
                keys: "0-5",
                action: "Clear or set rating",
            },
            ShortcutSpec {
                keys: "C / J",
                action: "Crop / Spot Heal",
            },
            ShortcutSpec {
                keys: "{primary}+Shift+R",
                action: "Resize image",
            },
            ShortcutSpec {
                keys: "Arrows / Shift+Arrows",
                action: "Move / resize crop",
            },
            ShortcutSpec {
                keys: "X",
                action: "Swap crop aspect ratio",
            },
            ShortcutSpec {
                keys: "Enter",
                action: "Apply crop",
            },
            ShortcutSpec {
                keys: "{primary}+Z / {primary}+Shift+Z / {primary}+Y",
                action: "Undo / Redo Spot Heal",
            },
            ShortcutSpec {
                keys: "/",
                action: "Refresh Spot Heal source",
            },
            ShortcutSpec {
                keys: "R L H V",
                action: "Rotate and flip",
            },
            ShortcutSpec {
                keys: "Delete",
                action: "Move to Trash",
            },
            ShortcutSpec {
                keys: "Shift+Delete",
                action: "Permanently delete",
            },
            ShortcutSpec {
                keys: "U",
                action: "Undo Trash",
            },
        ],
    },
    ShortcutGroup {
        heading: "Help",
        items: &[ShortcutSpec {
            keys: "F1 / ?",
            action: "Keyboard shortcuts",
        }],
    },
    ShortcutGroup {
        heading: "Mouse",
        items: &[
            ShortcutSpec {
                keys: "",
                action: "Drag to pan",
            },
            ShortcutSpec {
                keys: "",
                action: "Wheel or trackpad to zoom",
            },
            ShortcutSpec {
                keys: "",
                action: "Pinch on trackpad to zoom",
            },
            ShortcutSpec {
                keys: "",
                action: "Right-drag to resize Spot Heal brush",
            },
            ShortcutSpec {
                keys: "",
                action: "Double-click for Fit / Actual Size",
            },
            ShortcutSpec {
                keys: "",
                action: "Back / Forward buttons browse images",
            },
        ],
    },
];

/// Replace `{primary}` with the platform modifier name.
#[must_use]
pub(crate) fn format_shortcut_keys(keys: &str, primary: &str) -> String {
    keys.replace("{primary}", primary)
}

const SHORTCUT_ROW: &str = "{keys}  {action}";

/// About row joining a formatted key chord to its cataloged action.
///
/// The two spaces stay in every language. They are the gap between the chord
/// and the action, not sentence punctuation. A brace in the chord stays literal.
#[must_use]
pub(crate) fn shortcut_row(language: Language, keys: &str, action: &'static str) -> String {
    const _: () = crate::locale::assert_cataloged(SHORTCUT_ROW);
    language
        .fill(
            SHORTCUT_ROW,
            &[("keys", keys), ("action", language.text(action))],
        )
        .into_string()
}

/// Empty, opening, or failed-open copy for the startup card.
///
/// The file name is substituted after translation so a language can place the
/// subject where its grammar needs it. `load_error` is the sentence already
/// chosen for this failure. `allow_retry` decides whether the card offers
/// Retry. The decoder's own line stays in Image Information.
#[must_use]
pub(crate) fn empty_state_copy(
    language: Language,
    is_opening: bool,
    load_error: Option<&str>,
    allow_retry: bool,
    selected_file_name: Option<&str>,
) -> EmptyStateCopy {
    if is_opening {
        return EmptyStateCopy {
            heading: heading_for(
                language,
                OPENING_HEADING,
                OPENING_UNNAMED_HEADING,
                selected_file_name,
            ),
            description: language.text(OPENING_DESCRIPTION).to_owned(),
            show_retry: false,
        };
    }
    if let Some(error) = load_error {
        return EmptyStateCopy {
            heading: heading_for(
                language,
                FAILED_HEADING,
                FAILED_UNNAMED_HEADING,
                selected_file_name,
            ),
            description: bound_user_error(error),
            show_retry: allow_retry,
        };
    }
    EmptyStateCopy {
        heading: language.text(EMPTY_HEADING).to_owned(),
        description: language.text(FIRST_RUN_SCOPE).to_owned(),
        show_retry: false,
    }
}

/// Top-status line for an image that is opening or failed to open.
///
/// The status line and the empty-state card say the same sentence, so they
/// share one owner instead of formatting it twice in two languages.
#[must_use]
pub(crate) fn open_status(
    language: Language,
    is_opening: bool,
    has_error: bool,
    selected_file_name: Option<&str>,
) -> Option<String> {
    if has_error {
        return Some(heading_for(
            language,
            FAILED_HEADING,
            FAILED_UNNAMED_HEADING,
            selected_file_name,
        ));
    }
    is_opening.then(|| {
        heading_for(
            language,
            OPENING_HEADING,
            OPENING_UNNAMED_HEADING,
            selected_file_name,
        )
    })
}

/// Accessible and visible name for the empty-state Retry control.
#[must_use]
pub(crate) fn retry_label(language: Language, selected_file_name: Option<&str>) -> String {
    heading_for(
        language,
        RETRY_HEADING,
        RETRY_UNNAMED_HEADING,
        selected_file_name,
    )
}

/// Fill one open-status heading once. A brace inside the file name stays literal.
fn heading_with_subject(language: Language, template: &'static str, subject: &str) -> String {
    language
        .fill(template, &[("subject", subject)])
        .into_string()
}

fn heading_for(
    language: Language,
    named: &'static str,
    unnamed: &'static str,
    selected_file_name: Option<&str>,
) -> String {
    const _: () = crate::locale::assert_cataloged(OPENING_HEADING);
    const _: () = crate::locale::assert_cataloged(FAILED_HEADING);
    const _: () = crate::locale::assert_cataloged(RETRY_HEADING);
    let Some(name) = selected_file_name else {
        return language.text(unnamed).to_owned();
    };
    heading_with_subject(language, named, name)
}

/// Keep decoder and I/O errors from overflowing the empty-state card.
#[must_use]
pub(crate) fn bound_user_error(error: &str) -> String {
    let line = error.lines().next().unwrap_or(error).trim();
    if line.chars().count() <= MAX_EMPTY_ERROR_CHARS {
        return line.to_owned();
    }
    let bounded: String = line.chars().take(MAX_EMPTY_ERROR_CHARS).collect();
    format!("{bounded}...")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locale::is_cataloged;

    /// Every string this seam can show has a translation in all four languages.
    ///
    /// The lookup falls back to English for an uncataloged key, so without this
    /// the first surface a new user sees would quietly stay English while the
    /// menus around it changed language.
    #[test]
    fn every_visible_string_is_cataloged() {
        let mut visible: Vec<&'static str> = vec![
            FIRST_RUN_SCOPE,
            OPENING_DESCRIPTION,
            OPENING_HEADING,
            FAILED_HEADING,
            EMPTY_HEADING,
            OPENING_UNNAMED_HEADING,
            FAILED_UNNAMED_HEADING,
            RETRY_HEADING,
            RETRY_UNNAMED_HEADING,
            SHORTCUT_ROW,
        ];
        for group in ABOUT_SHORTCUT_GROUPS {
            visible.push(group.heading);
            visible.extend(group.items.iter().map(|item| item.action));
        }
        let missing: Vec<_> = visible
            .into_iter()
            .filter(|source| !is_cataloged(source))
            .collect();
        assert!(
            missing.is_empty(),
            "uncataloged first-run copy: {missing:?}"
        );
    }

    #[test]
    fn headings_substitute_the_file_name_after_translation() {
        let opening = empty_state_copy(Language::German, true, None, true, Some("night.png"));
        assert_eq!(opening.heading, "night.png wird geöffnet");
        assert_eq!(
            opening.description,
            "Lokale Dekodierung, während das Fenster reaktionsfähig bleibt."
        );

        let unnamed = empty_state_copy(Language::Spanish, true, None, true, None);
        assert_eq!(unnamed.heading, "Abriendo la imagen");

        let failed = empty_state_copy(
            Language::French,
            false,
            Some("Le fichier est endommagé ou incomplet."),
            false,
            Some("a.png"),
        );
        assert_eq!(failed.heading, "Impossible d’ouvrir a.png");
        assert_eq!(failed.description, "Le fichier est endommagé ou incomplet.");
        assert!(!failed.show_retry);
    }

    #[test]
    fn status_line_and_empty_card_say_the_same_sentence() {
        for language in [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
        ] {
            for name in [Some("night.png"), None] {
                assert_eq!(
                    open_status(language, true, false, name).as_deref(),
                    Some(
                        empty_state_copy(language, true, None, true, name)
                            .heading
                            .as_str()
                    ),
                );
                assert_eq!(
                    open_status(language, false, true, name).as_deref(),
                    Some(
                        empty_state_copy(language, false, Some("failed"), true, name)
                            .heading
                            .as_str()
                    ),
                );
            }
            assert_eq!(open_status(language, false, false, None), None);
        }
    }

    #[test]
    fn user_facing_copy_names_the_collage_not_the_module() {
        let actions: Vec<_> = ABOUT_SHORTCUT_GROUPS
            .iter()
            .flat_map(|group| group.items.iter())
            .map(|item| item.action)
            .collect();
        assert!(
            !actions.iter().any(|action| action.contains("mosaic")),
            "the user-facing name is collage: {actions:?}"
        );
    }

    #[test]
    fn about_catalog_covers_pages_reload_panels_and_fit() {
        let rendered: Vec<_> = ABOUT_SHORTCUT_GROUPS
            .iter()
            .flat_map(|group| group.items.iter())
            .map(|item| {
                format!(
                    "{} {}",
                    format_shortcut_keys(item.keys, "Ctrl"),
                    item.action
                )
            })
            .collect();
        for expected in [
            "[ / ] Previous / next page or frame",
            "F5 Reload file",
            "T G I Panels",
            "Space Fit; hold to pan",
            "O / Ctrl+O Open file",
            "Page Up / Page Down Previous / next image or collage group",
            "F / F11 Fullscreen",
            "Up / Shift+G Full-image collage",
            "Esc Leave tool, compare, collage, or fullscreen",
            "Ctrl+Shift+S Save As",
            "Ctrl+C Copy image",
            "Delete Move to Trash",
            "U Undo Trash",
        ] {
            assert!(
                rendered.iter().any(|line| line == expected),
                "missing Help shortcut {expected}: {rendered:?}"
            );
        }
        assert!(!rendered.iter().any(|line| line.contains("A / D")));
        assert_eq!(format_shortcut_keys("{primary}+0", "Cmd"), "Cmd+0");
        assert!(
            rendered
                .iter()
                .any(|line| line == "F1 / ? Keyboard shortcuts")
        );
    }

    #[test]
    fn about_shortcut_row_fills_the_action_once() {
        assert_eq!(
            shortcut_row(Language::English, "F5", "Reload file"),
            "F5  Reload file"
        );
        assert_eq!(
            shortcut_row(Language::Spanish, "F5", "Reload file"),
            "F5  Volver a cargar el archivo"
        );
        assert_eq!(
            shortcut_row(Language::French, "[ / ]", "Previous / next page or frame"),
            "[ / ]  Page ou trame précédente / suivante"
        );
        assert_eq!(
            shortcut_row(Language::German, "F5", "Reload file"),
            "F5  Datei neu laden"
        );
        assert_eq!(
            shortcut_row(Language::English, "keep {action}", "Reload file"),
            "keep {action}  Reload file"
        );
        let pseudo = shortcut_row(Language::Pseudo, "F5", "Reload file");
        assert!(pseudo.contains("F5"));
        assert!(pseudo.contains("Reload file"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{keys}"));
        assert!(!pseudo.contains("{action}"));
    }

    #[test]
    fn readme_shortcut_rows_appear_in_the_catalog() {
        for (name, markdown) in [
            ("README", include_str!("../../../README.md")),
            ("controls", include_str!("../../../docs/CONTROLS.md")),
        ] {
            assert_shortcut_table(name, markdown);
        }
    }

    fn assert_shortcut_table(name: &str, markdown: &str) {
        let table = markdown
            .split_once("| Action | Control |\n| --- | --- |\n")
            .unwrap_or_else(|| panic!("{name} shortcut table"))
            .1;
        let catalog: Vec<String> = ABOUT_SHORTCUT_GROUPS
            .iter()
            .flat_map(|group| group.items.iter())
            .map(|item| {
                format!(
                    "{} {}",
                    format_shortcut_keys(item.keys, "Ctrl"),
                    item.action
                )
            })
            .collect();
        let joined = catalog.join("\n");
        let mut rows = 0;
        for line in table.lines() {
            if !line.starts_with('|') {
                break;
            }
            let mut cells = line.trim_matches('|').split('|');
            let action = cells.next().unwrap_or("").trim();
            rows += 1;
            let needle = match action {
                "Open typed path" => "Open file",
                "Folder order"
                | "Interface language"
                | "Show unrated photos"
                | "Show RAW+JPEG pairs once" => continue,
                "Previous or next image" => "Previous / next image",
                "Previous or next page or frame" => "Previous / next page or frame",
                "Pan" => "Drag to pan",
                "Fit or actual size" => "Actual size",
                "Tools, folder previews, image information" => "Panels",
                "Rate or clear rating" => "Clear or set rating",
                "Composition guide overlay" => "Cycle / flip composition guide",
                "Exposure clipping & focus peaking" => "Toggle exposure clipping overlay",
                "Reload after an external edit" => "Reload file",
                "Print or export PDF" => "Print",
                "Move current image to Trash" => "Move to Trash",
                "Undo the latest recoverable Trash action" => "Undo Trash",
                "Browse with the mouse" => "Back / Forward buttons browse images",
                other => other,
            };
            let slash = needle.replace(" or ", " / ");
            assert!(
                joined.contains(needle) || joined.contains(&slash),
                "{name} row {action:?} is missing from the shortcut catalog as {needle:?}"
            );
        }
        let minimum = if name == "README" { 6 } else { 20 };
        assert!(rows >= minimum, "{name} shortcut table parsed {rows} rows");
    }

    #[test]
    fn open_heading_fills_the_subject_once() {
        assert_eq!(
            open_status(Language::English, true, false, Some("night.png")).as_deref(),
            Some("Opening night.png")
        );
        assert_eq!(
            open_status(Language::Spanish, true, false, Some("night.png")).as_deref(),
            Some("Abriendo night.png")
        );
        assert_eq!(
            open_status(Language::French, false, true, Some("night.png")).as_deref(),
            Some("Impossible d\u{2019}ouvrir night.png")
        );
        assert_eq!(
            retry_label(Language::German, Some("night.png")),
            "night.png erneut \u{00F6}ffnen"
        );
        assert_eq!(
            heading_with_subject(Language::English, OPENING_HEADING, "keep {subject}"),
            "Opening keep {subject}"
        );
        let pseudo = heading_with_subject(Language::Pseudo, FAILED_HEADING, "night.png");
        assert!(pseudo.contains("night.png"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{subject}"));
    }

    #[test]
    fn empty_state_copy_distinguishes_first_run_opening_and_failure() {
        let first = empty_state_copy(Language::English, false, None, true, None);
        assert_eq!(first.heading, "Open an image");
        assert_eq!(first.description, FIRST_RUN_SCOPE);
        assert!(first.description.contains("drop a file or folder"));
        assert!(!first.show_retry);

        let opening = empty_state_copy(Language::English, true, None, true, Some("night.png"));
        assert_eq!(opening.heading, "Opening night.png");
        assert_eq!(opening.description, OPENING_DESCRIPTION);
        assert!(!opening.show_retry);

        let failed = empty_state_copy(
            Language::English,
            false,
            Some("The file is damaged or incomplete."),
            false,
            Some("night.png"),
        );
        assert_eq!(failed.heading, "Could not open night.png");
        assert_eq!(failed.description, "The file is damaged or incomplete.");
        assert!(!failed.show_retry);

        let retryable = empty_state_copy(
            Language::English,
            false,
            Some("viewr doesn't have permission to read this file."),
            true,
            Some("night.png"),
        );
        assert_eq!(
            retryable.description,
            "viewr doesn't have permission to read this file."
        );
        assert!(retryable.show_retry);
    }

    #[test]
    fn user_errors_keep_one_short_line() {
        let long = "x".repeat(200);
        let bounded = bound_user_error(&format!("{long}\nsecond line"));
        assert_eq!(bounded.chars().count(), MAX_EMPTY_ERROR_CHARS + 3);
        assert!(bounded.ends_with("..."));
        assert!(!bounded.contains('\n'));
        assert_eq!(bound_user_error("  neat  "), "neat");
        let wide = "é".repeat(200);
        let bounded_wide = bound_user_error(&wide);
        assert_eq!(bounded_wide.chars().count(), MAX_EMPTY_ERROR_CHARS + 3);
        assert!(bounded_wide.ends_with("..."));
        assert!(!bounded_wide.contains('\n'));
    }

    #[test]
    fn every_language_gives_each_top_menu_a_unique_letter_from_its_title() {
        use super::{TopMenu, menu_access_keys};
        for language in [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
        ] {
            let keys = menu_access_keys(language);
            assert_eq!(keys.len(), TopMenu::ALL.len(), "{language:?}");
            for (index, (menu, letter)) in keys.iter().enumerate() {
                assert_eq!(*menu, TopMenu::ALL[index], "menu-bar order");
                assert!(
                    language
                        .text(menu.source())
                        .to_ascii_lowercase()
                        .contains(*letter),
                    "{language:?} {menu:?} letter {letter} is not in its title"
                );
                assert!(
                    keys[..index].iter().all(|(_, earlier)| earlier != letter),
                    "{language:?} reuses {letter}"
                );
            }
        }
        let english: Vec<char> = menu_access_keys(Language::English)
            .into_iter()
            .map(|(_, letter)| letter)
            .collect();
        assert_eq!(english, ['f', 'e', 'v', 't', 'h']);
        let french = menu_access_keys(Language::French);
        assert_eq!(french[2], (TopMenu::View, 'a'));
        assert_eq!(
            french[4],
            (TopMenu::Help, 'i'),
            "Aide yields A to Affichage"
        );
    }
}
