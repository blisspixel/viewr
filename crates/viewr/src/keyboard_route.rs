//! Pure keyboard routing policy for viewer shortcuts.
//!
//! The event loop owns focus, menus, and action dispatch. This module owns only
//! which keys are consumed as viewer shortcuts versus left for widgets.

use crate::ratings::RatingAssignment;
use winit::event::ElementState;
use winit::keyboard::{Key, ModifiersState, NamedKey};

#[must_use]
pub(crate) fn single_key_shortcut_allowed(modifiers: ModifiersState) -> bool {
    !modifiers.control_key() && !modifiers.alt_key() && !modifiers.super_key()
}

/// Quit is a global application command, including while a popup owns focus.
#[must_use]
pub(crate) fn is_exit_shortcut(key: &Key, modifiers: ModifiersState) -> bool {
    let primary = if cfg!(target_os = "macos") {
        modifiers.super_key()
    } else {
        modifiers.control_key()
    };
    primary
        && !modifiers.alt_key()
        && !modifiers.shift_key()
        && matches!(key, Key::Character(character) if character.eq_ignore_ascii_case("q"))
}

/// Fullscreen toggles once for bare F or F11. Repeated press events are consumed
/// by the event loop without toggling again.
#[must_use]
pub(crate) fn is_fullscreen_toggle_key(key: &Key, modifiers: ModifiersState) -> bool {
    matches!(key, Key::Named(NamedKey::F11))
        || (single_key_shortcut_allowed(modifiers)
            && matches!(key, Key::Character(character) if character.eq_ignore_ascii_case("f")))
}

#[must_use]
pub(crate) fn rating_assignment_for_key(key: &str, repeat: bool) -> Option<RatingAssignment> {
    if repeat {
        return None;
    }
    match key {
        "0" => Some(RatingAssignment::Clear),
        "1" | "2" | "3" | "4" | "5" => {
            crate::ratings::Rating::new(key.as_bytes()[0] - b'0').map(RatingAssignment::Set)
        }
        _ => None,
    }
}

/// Crop and Spot Heal own digit keys while they are active.
#[must_use]
pub(crate) const fn rating_keys_apply(is_cropping: bool, is_healing: bool) -> bool {
    !is_cropping && !is_healing
}

/// Overlay and mode facts Escape inspects, in product order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // independent overlay and mode facts, not a flag soup
pub(crate) struct EscapeContext {
    pub context_menu_open: bool,
    pub is_cropping: bool,
    pub is_healing: bool,
    pub is_compare: bool,
    pub is_mosaic: bool,
    pub empty_rating_filter: bool,
    pub is_fullscreen: bool,
}

/// What Escape should do, in product order: overlay, edit, compare, mosaic, filter, fullscreen.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EscapeAction {
    None,
    CloseContextMenu,
    CancelCrop,
    LeaveHeal,
    LeaveCompare,
    LeaveMosaic,
    ClearRatingFilter,
    LeaveFullscreen,
}

#[must_use]
pub(crate) const fn escape_action(context: EscapeContext) -> EscapeAction {
    if context.context_menu_open {
        EscapeAction::CloseContextMenu
    } else if context.is_cropping {
        EscapeAction::CancelCrop
    } else if context.is_healing {
        EscapeAction::LeaveHeal
    } else if context.is_compare {
        EscapeAction::LeaveCompare
    } else if context.is_mosaic {
        EscapeAction::LeaveMosaic
    } else if context.empty_rating_filter {
        EscapeAction::ClearRatingFilter
    } else if context.is_fullscreen {
        EscapeAction::LeaveFullscreen
    } else {
        EscapeAction::None
    }
}

/// A widget popup owns an event if it was open before processing or remains open
/// afterward. Escape can close a popup while egui processes the event, so the
/// post-event state alone is not sufficient.
#[must_use]
pub(crate) const fn widget_popup_owns_event(was_open: bool, is_open: bool) -> bool {
    was_open || is_open
}

/// A widget popup owns its Escape press, and a held key must not advance to the
/// viewer's next Escape layer after that popup closes.
#[must_use]
pub(crate) const fn escape_press_reaches_app(repeat: bool, widget_popup_owns_event: bool) -> bool {
    !repeat && !widget_popup_owns_event
}

#[must_use]
pub(crate) fn is_space_key(key: &Key) -> bool {
    matches!(key, Key::Named(NamedKey::Space))
        || matches!(key, Key::Character(character) if character.as_str() == " ")
}

#[must_use]
pub(crate) fn is_z_key(key: &Key) -> bool {
    matches!(key, Key::Character(character) if character.eq_ignore_ascii_case("z"))
}

#[must_use]
pub(crate) fn loupe_release_must_unwind(
    key: &Key,
    state: ElementState,
    loupe_active: bool,
) -> bool {
    loupe_active && state == ElementState::Released && is_z_key(key)
}

/// Bare Z (no Ctrl, Cmd, Alt, or Shift) activates the hold-to-inspect loupe.
#[must_use]
pub(crate) fn is_loupe_trigger_key(key: &Key, modifiers: ModifiersState) -> bool {
    single_key_shortcut_allowed(modifiers) && !modifiers.shift_key() && is_z_key(key)
}

#[must_use]
pub(crate) fn space_release_must_unwind(key: &Key, state: ElementState, space_held: bool) -> bool {
    space_held && state == ElementState::Released && is_space_key(key)
}

/// Only the first press in one Space hold initializes temporary pan state.
#[must_use]
pub(crate) const fn space_press_starts_hold(space_held: bool) -> bool {
    !space_held
}

/// A Space tap fits in every viewing or edit mode. A completed pan or an overlay
/// that owns input suppresses Fit.
#[must_use]
pub(crate) const fn space_tap_fits(space_dragged: bool, input_owned_by_overlay: bool) -> bool {
    !space_dragged && !input_owned_by_overlay
}

/// Key repeat belongs only to continuous viewer actions. Discrete commands such
/// as dialogs, mode and panel toggles, transforms, Escape, reload, delete, and
/// undo run once per physical key press.
#[must_use]
pub(crate) fn repeated_viewer_action_allowed(key: &Key, is_cropping: bool) -> bool {
    match key {
        Key::Character(character) => {
            matches!(character.as_str(), "+" | "=" | "-" | "_" | "[" | "]")
        }
        Key::Named(
            NamedKey::ArrowRight
            | NamedKey::ArrowLeft
            | NamedKey::Home
            | NamedKey::End
            | NamedKey::PageUp
            | NamedKey::PageDown,
        ) => true,
        Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp) => is_cropping,
        _ => false,
    }
}

#[cfg(test)]
#[must_use]
pub(crate) fn route_consumed_keyboard_key(
    key: &Key,
    is_cropping: bool,
    is_healing: bool,
    is_fullscreen: bool,
) -> bool {
    route_consumed_keyboard_key_in_context(
        key,
        EscapeContext {
            context_menu_open: false,
            is_cropping,
            is_healing,
            is_compare: false,
            is_mosaic: false,
            empty_rating_filter: false,
            is_fullscreen,
        },
    )
}

#[cfg(test)]
#[must_use]
pub(crate) fn route_consumed_keyboard_key_in_context(key: &Key, context: EscapeContext) -> bool {
    route_consumed_keyboard_key_with_modifiers(key, context, false)
}

#[must_use]
pub(crate) fn route_consumed_keyboard_key_with_modifiers(
    key: &Key,
    context: EscapeContext,
    primary_modifier: bool,
) -> bool {
    match key {
        Key::Character(character) => {
            let character = character.as_str();
            matches!(character, "+" | "=" | "-" | "_" | "/" | "?" | "[" | "]")
                || (primary_modifier && matches!(character, "0" | "1"))
                || (primary_modifier && character.eq_ignore_ascii_case("p"))
                || [
                    "k", "o", "t", "g", "i", "r", "l", "h", "v", "s", "c", "j", "u", "f", "z", "y",
                    "e", "p",
                ]
                .iter()
                .any(|shortcut| character.eq_ignore_ascii_case(shortcut))
                || (context.is_cropping && character.eq_ignore_ascii_case("x"))
        }
        Key::Named(
            NamedKey::ArrowRight
            | NamedKey::ArrowLeft
            | NamedKey::Home
            | NamedKey::End
            | NamedKey::PageUp
            | NamedKey::PageDown
            | NamedKey::F1
            | NamedKey::F5
            | NamedKey::F11
            | NamedKey::ArrowUp,
        ) => true,
        Key::Named(NamedKey::ArrowDown) => context.is_cropping || context.is_mosaic,
        Key::Named(NamedKey::Tab) => context.is_compare,
        Key::Named(NamedKey::Escape) => escape_action(context) != EscapeAction::None,
        key if is_trash_shortcut_key(key) => context.is_mosaic || context.is_compare,
        _ => false,
    }
}

#[must_use]
pub(crate) fn is_trash_shortcut_key(key: &Key) -> bool {
    matches!(key, Key::Named(NamedKey::Delete))
        || (cfg!(target_os = "macos") && matches!(key, Key::Named(NamedKey::Backspace)))
}

/// Delete versus Shift+Delete. The event loop binds both to the same focused
/// ready photo, including in the full-image collage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DeletionShortcut {
    Trash,
    PermanentDelete,
}

#[must_use]
pub(crate) const fn deletion_shortcut(shift: bool) -> DeletionShortcut {
    if shift {
        DeletionShortcut::PermanentDelete
    } else {
        DeletionShortcut::Trash
    }
}

/// `?` and F1 open the shortcut panel. Shift+`/` is the same physical key as
/// `?` when the logical character stays `/`. Crop, Spot Heal, a text field,
/// and another modal pass `blocked` so those owners keep the key.
#[must_use]
pub(crate) fn opens_keyboard_shortcuts(
    key: &Key,
    modifiers: ModifiersState,
    blocked: bool,
) -> bool {
    if blocked || modifiers.control_key() || modifiers.alt_key() || modifiers.super_key() {
        return false;
    }
    match key {
        Key::Named(NamedKey::F1) => !modifiers.shift_key(),
        Key::Character(character) => {
            let character = character.as_str();
            character == "?" || (character == "/" && modifiers.shift_key())
        }
        _ => false,
    }
}

/// A held key's repeat is not a new press. Holding `?` or F1 after it opens
/// the shortcut panel must not dismiss that panel.
#[must_use]
pub(crate) const fn shortcut_key_is_a_new_press(pressed: bool, repeat: bool) -> bool {
    pressed && !repeat
}

/// While the shortcut panel is open, a new non-navigation key press closes it
/// and must not also run that key's command. Modifier keys, `Tab`, and scroll
/// navigation keys stay with the modal so keyboard and assistive-technology
/// users can scroll and focus its contents.
#[must_use]
pub(crate) fn shortcuts_panel_takes_key(
    panel_open: bool,
    pressed: bool,
    text_input: bool,
    key: &Key,
) -> bool {
    panel_open
        && pressed
        && !text_input
        && !matches!(
            key,
            Key::Named(
                NamedKey::Shift
                    | NamedKey::Control
                    | NamedKey::Alt
                    | NamedKey::AltGraph
                    | NamedKey::Super
                    | NamedKey::Meta
                    | NamedKey::Hyper
                    | NamedKey::Tab
                    | NamedKey::ArrowUp
                    | NamedKey::ArrowDown
                    | NamedKey::PageUp
                    | NamedKey::PageDown
                    | NamedKey::Home
                    | NamedKey::End
            )
        )
}

/// Keys collage must receive even when a photo button holds AccessKit focus.
#[must_use]
pub(crate) fn mosaic_key_reaches_app(key: &Key) -> bool {
    matches!(
        key,
        Key::Named(
            NamedKey::Enter
                | NamedKey::ArrowLeft
                | NamedKey::ArrowRight
                | NamedKey::ArrowUp
                | NamedKey::ArrowDown
                | NamedKey::Home
                | NamedKey::End
                | NamedKey::PageUp
                | NamedKey::PageDown
        )
    ) || is_trash_shortcut_key(key)
        || matches!(
            key,
            Key::Character(character)
                if character.eq_ignore_ascii_case("u")
                    || character.eq_ignore_ascii_case("c")
                    || character.eq_ignore_ascii_case("g")
        )
}

/// Tab and Shift+Tab switch the focused compare side without letting unmodified
/// Tab focus diverge from active selection inside the full-window overlay.
#[must_use]
pub(crate) fn compare_tab_switches_pane(modifiers: ModifiersState) -> bool {
    !modifiers.control_key() && !modifiers.alt_key() && !modifiers.super_key()
}

/// Keys two-up compare must receive even when a pane holds AccessKit focus.
#[must_use]
pub(crate) fn compare_key_reaches_app(key: &Key) -> bool {
    matches!(
        key,
        Key::Named(
            NamedKey::Tab
                | NamedKey::Enter
                | NamedKey::ArrowDown
                | NamedKey::ArrowLeft
                | NamedKey::ArrowRight
                | NamedKey::PageUp
                | NamedKey::PageDown
                | NamedKey::Home
                | NamedKey::End
                | NamedKey::Space
        )
    ) || is_trash_shortcut_key(key)
        || is_space_key(key)
        || matches!(
            key,
            Key::Character(character)
                if matches!(
                    character.as_str(),
                    "+" | "=" | "-" | "_" | "0" | "1" | "2" | "3" | "4" | "5"
                ) || character.eq_ignore_ascii_case("u")
                    || character.eq_ignore_ascii_case("c")
                    || character.eq_ignore_ascii_case("g")
                    || character.eq_ignore_ascii_case("j")
                    || character.eq_ignore_ascii_case("r")
                    || character.eq_ignore_ascii_case("l")
                    || character.eq_ignore_ascii_case("h")
                    || character.eq_ignore_ascii_case("v")
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consumed_keyboard_routing_preserves_shortcuts_without_hijacking_controls() {
        assert!(route_consumed_keyboard_key(
            &Key::Character("t".into()),
            false,
            false,
            false,
        ));
        assert!(route_consumed_keyboard_key(
            &Key::Character("+".into()),
            false,
            false,
            false,
        ));
        assert!(route_consumed_keyboard_key(
            &Key::Character("j".into()),
            false,
            false,
            false,
        ));
        for key in ["b", "B", "m", "M", "x", "X"] {
            assert!(
                !route_consumed_keyboard_key(&Key::Character(key.into()), false, false, false),
                "unused culling key {key} must not be intercepted"
            );
        }
        assert!(route_consumed_keyboard_key(
            &Key::Character("x".into()),
            true,
            false,
            false,
        ));
        assert!(is_trash_shortcut_key(&Key::Named(NamedKey::Delete)));
        assert_eq!(
            is_trash_shortcut_key(&Key::Named(NamedKey::Backspace)),
            cfg!(target_os = "macos")
        );
        assert!(route_consumed_keyboard_key(
            &Key::Character("z".into()),
            false,
            false,
            false,
        ));
        assert!(route_consumed_keyboard_key(
            &Key::Character("[".into()),
            false,
            false,
            false,
        ));
        assert!(route_consumed_keyboard_key(
            &Key::Character("]".into()),
            false,
            false,
            false,
        ));
        assert!(route_consumed_keyboard_key(
            &Key::Character("p".into()),
            false,
            false,
            false,
        ));
        assert!(!route_consumed_keyboard_key(
            &Key::Character("a".into()),
            false,
            false,
            false,
        ));
        assert!(route_consumed_keyboard_key_with_modifiers(
            &Key::Character("p".into()),
            EscapeContext {
                context_menu_open: false,
                is_cropping: false,
                is_healing: false,
                is_compare: false,
                is_mosaic: false,
                empty_rating_filter: false,
                is_fullscreen: false,
            },
            true,
        ));
        assert!(single_key_shortcut_allowed(ModifiersState::default()));
        assert!(single_key_shortcut_allowed(ModifiersState::SHIFT));
        assert!(!single_key_shortcut_allowed(ModifiersState::CONTROL));
        assert!(!single_key_shortcut_allowed(ModifiersState::ALT));
        assert!(!single_key_shortcut_allowed(ModifiersState::SUPER));
    }

    #[test]
    fn fullscreen_keys_respect_modifiers_and_space_repeat_preserves_pan_state() {
        assert!(is_fullscreen_toggle_key(
            &Key::Character("f".into()),
            ModifiersState::default()
        ));
        assert!(is_fullscreen_toggle_key(
            &Key::Character("F".into()),
            ModifiersState::SHIFT
        ));
        assert!(!is_fullscreen_toggle_key(
            &Key::Character("f".into()),
            ModifiersState::CONTROL
        ));
        assert!(is_fullscreen_toggle_key(
            &Key::Named(NamedKey::F11),
            ModifiersState::CONTROL
        ));
        assert!(space_press_starts_hold(false));
        assert!(!space_press_starts_hold(true));
    }

    #[test]
    fn named_keys_include_browse_reload_fullscreen_and_escape() {
        assert!(route_consumed_keyboard_key(
            &Key::Named(NamedKey::ArrowRight),
            true,
            false,
            false,
        ));
        assert!(route_consumed_keyboard_key(
            &Key::Named(NamedKey::Escape),
            true,
            false,
            false,
        ));
        assert!(route_consumed_keyboard_key(
            &Key::Named(NamedKey::Escape),
            false,
            true,
            false,
        ));
        assert!(route_consumed_keyboard_key(
            &Key::Named(NamedKey::Escape),
            false,
            false,
            true,
        ));
        assert!(!route_consumed_keyboard_key(
            &Key::Named(NamedKey::Escape),
            false,
            false,
            false,
        ));
        assert!(route_consumed_keyboard_key(
            &Key::Named(NamedKey::ArrowRight),
            false,
            false,
            false,
        ));
        assert!(route_consumed_keyboard_key(
            &Key::Named(NamedKey::F5),
            false,
            false,
            false,
        ));
        assert!(route_consumed_keyboard_key(
            &Key::Named(NamedKey::F11),
            false,
            false,
            false,
        ));
        for key in [
            NamedKey::Home,
            NamedKey::End,
            NamedKey::PageUp,
            NamedKey::PageDown,
        ] {
            assert!(route_consumed_keyboard_key(
                &Key::Named(key),
                false,
                false,
                false,
            ));
        }
        assert!(!route_consumed_keyboard_key(
            &Key::Named(NamedKey::ArrowDown),
            false,
            true,
            false,
        ));
        assert!(!route_consumed_keyboard_key(
            &Key::Named(NamedKey::Enter),
            true,
            false,
            false,
        ));
        assert!(!route_consumed_keyboard_key(
            &Key::Named(NamedKey::Space),
            false,
            false,
            false,
        ));
    }

    #[test]
    fn question_mark_and_f1_open_the_shortcut_panel() {
        assert!(route_consumed_keyboard_key(
            &Key::Named(NamedKey::F1),
            false,
            false,
            false,
        ));
        assert!(route_consumed_keyboard_key(
            &Key::Character("?".into()),
            false,
            false,
            false,
        ));
        assert!(opens_keyboard_shortcuts(
            &Key::Named(NamedKey::F1),
            ModifiersState::default(),
            false,
        ));
        assert!(opens_keyboard_shortcuts(
            &Key::Character("?".into()),
            ModifiersState::SHIFT,
            false,
        ));
        assert!(opens_keyboard_shortcuts(
            &Key::Character("/".into()),
            ModifiersState::SHIFT,
            false,
        ));
        assert!(!opens_keyboard_shortcuts(
            &Key::Character("/".into()),
            ModifiersState::default(),
            false,
        ));
        assert!(!opens_keyboard_shortcuts(
            &Key::Named(NamedKey::F1),
            ModifiersState::default(),
            true,
        ));
        assert!(!opens_keyboard_shortcuts(
            &Key::Named(NamedKey::F1),
            ModifiersState::CONTROL,
            false,
        ));
    }

    #[test]
    fn shortcut_panel_closes_on_a_new_key_press() {
        assert!(shortcut_key_is_a_new_press(true, false));
        assert!(!shortcut_key_is_a_new_press(true, true));
        assert!(!shortcut_key_is_a_new_press(false, false));
        let escape = Key::Named(NamedKey::Escape);
        assert!(shortcuts_panel_takes_key(
            true,
            shortcut_key_is_a_new_press(true, false),
            false,
            &escape,
        ));
        assert!(!shortcuts_panel_takes_key(
            true,
            shortcut_key_is_a_new_press(true, true),
            false,
            &escape,
        ));
        assert!(!shortcuts_panel_takes_key(true, true, true, &escape));
        assert!(!shortcuts_panel_takes_key(false, true, false, &escape));
        assert!(!shortcuts_panel_takes_key(true, false, false, &escape));
        for retained in [
            NamedKey::Shift,
            NamedKey::Control,
            NamedKey::Alt,
            NamedKey::Super,
            NamedKey::Tab,
            NamedKey::ArrowUp,
            NamedKey::ArrowDown,
            NamedKey::PageUp,
            NamedKey::PageDown,
            NamedKey::Home,
            NamedKey::End,
        ] {
            assert!(
                !shortcuts_panel_takes_key(true, true, false, &Key::Named(retained)),
                "{retained:?} must stay with the shortcuts modal for scrolling/focus"
            );
        }
    }

    #[test]
    fn collage_vertical_keys_follow_single_to_group_to_single_hierarchy() {
        assert!(route_consumed_keyboard_key(
            &Key::Named(NamedKey::ArrowUp),
            false,
            false,
            false,
        ));
        let collage = EscapeContext {
            context_menu_open: false,
            is_cropping: false,
            is_healing: false,
            is_compare: false,
            is_mosaic: true,
            empty_rating_filter: false,
            is_fullscreen: false,
        };
        assert!(route_consumed_keyboard_key_in_context(
            &Key::Named(NamedKey::ArrowDown),
            collage,
        ));
        assert!(route_consumed_keyboard_key_in_context(
            &Key::Named(NamedKey::ArrowUp),
            collage,
        ));
        assert!(route_consumed_keyboard_key_in_context(
            &Key::Named(NamedKey::Delete),
            collage,
        ));
        let compare = EscapeContext {
            context_menu_open: false,
            is_cropping: false,
            is_healing: false,
            is_compare: true,
            is_mosaic: false,
            empty_rating_filter: false,
            is_fullscreen: false,
        };
        assert!(route_consumed_keyboard_key_in_context(
            &Key::Named(NamedKey::Tab),
            compare,
        ));
        assert!(route_consumed_keyboard_key_in_context(
            &Key::Named(NamedKey::Delete),
            compare,
        ));
        assert!(!route_consumed_keyboard_key(
            &Key::Named(NamedKey::Delete),
            false,
            false,
            false,
        ));
        assert_eq!(deletion_shortcut(false), DeletionShortcut::Trash);
        assert_eq!(deletion_shortcut(true), DeletionShortcut::PermanentDelete);
        assert!(mosaic_key_reaches_app(&Key::Named(NamedKey::Delete)));
        assert!(mosaic_key_reaches_app(&Key::Named(NamedKey::Enter)));
        assert!(mosaic_key_reaches_app(&Key::Character("u".into())));
        assert!(mosaic_key_reaches_app(&Key::Character("C".into())));
        assert!(mosaic_key_reaches_app(&Key::Character("G".into())));
        assert!(!mosaic_key_reaches_app(&Key::Character("r".into())));
        assert!(compare_key_reaches_app(&Key::Named(NamedKey::Tab)));
        assert!(compare_key_reaches_app(&Key::Named(NamedKey::Enter)));
        assert!(compare_key_reaches_app(&Key::Named(NamedKey::PageUp)));
        assert!(compare_key_reaches_app(&Key::Named(NamedKey::PageDown)));
        assert!(compare_key_reaches_app(&Key::Character("1".into())));
        assert!(compare_key_reaches_app(&Key::Character("+".into())));
        assert!(compare_key_reaches_app(&Key::Named(NamedKey::ArrowDown)));
        assert!(compare_key_reaches_app(&Key::Character("C".into())));
        assert!(compare_key_reaches_app(&Key::Character("G".into())));
        assert!(compare_key_reaches_app(&Key::Character("j".into())));
        assert!(compare_key_reaches_app(&Key::Character("r".into())));
        assert!(!compare_key_reaches_app(&Key::Character("b".into())));
        assert!(compare_tab_switches_pane(ModifiersState::empty()));
        assert!(compare_tab_switches_pane(ModifiersState::SHIFT));
        assert!(!compare_tab_switches_pane(ModifiersState::CONTROL));
        assert!(!compare_tab_switches_pane(ModifiersState::ALT));
    }

    #[test]
    fn escape_leaves_compare_before_collage_and_fullscreen() {
        assert_eq!(
            escape_action(EscapeContext {
                context_menu_open: false,
                is_cropping: false,
                is_healing: false,
                is_compare: true,
                is_mosaic: true,
                empty_rating_filter: true,
                is_fullscreen: true,
            }),
            EscapeAction::LeaveCompare
        );
    }

    #[test]
    fn escape_and_rating_keys_follow_edit_then_fullscreen_order() {
        assert!(rating_keys_apply(false, false));
        assert!(!rating_keys_apply(true, false));
        assert!(!rating_keys_apply(false, true));
        assert_eq!(
            escape_action(EscapeContext {
                context_menu_open: true,
                is_cropping: true,
                is_healing: true,
                is_compare: true,
                is_mosaic: true,
                empty_rating_filter: true,
                is_fullscreen: true,
            }),
            EscapeAction::CloseContextMenu
        );
        assert_eq!(
            escape_action(EscapeContext {
                context_menu_open: false,
                is_cropping: true,
                is_healing: true,
                is_compare: true,
                is_mosaic: true,
                empty_rating_filter: true,
                is_fullscreen: true,
            }),
            EscapeAction::CancelCrop
        );
        assert_eq!(
            escape_action(EscapeContext {
                context_menu_open: false,
                is_cropping: false,
                is_healing: true,
                is_compare: true,
                is_mosaic: true,
                empty_rating_filter: true,
                is_fullscreen: true,
            }),
            EscapeAction::LeaveHeal
        );
        assert_eq!(
            escape_action(EscapeContext {
                context_menu_open: false,
                is_cropping: false,
                is_healing: false,
                is_compare: false,
                is_mosaic: true,
                empty_rating_filter: true,
                is_fullscreen: true,
            }),
            EscapeAction::LeaveMosaic
        );
        assert_eq!(
            escape_action(EscapeContext {
                context_menu_open: false,
                is_cropping: false,
                is_healing: false,
                is_compare: false,
                is_mosaic: false,
                empty_rating_filter: true,
                is_fullscreen: true,
            }),
            EscapeAction::ClearRatingFilter
        );
        assert_eq!(
            escape_action(EscapeContext {
                context_menu_open: false,
                is_cropping: false,
                is_healing: false,
                is_compare: false,
                is_mosaic: false,
                empty_rating_filter: false,
                is_fullscreen: true,
            }),
            EscapeAction::LeaveFullscreen
        );
        assert_eq!(
            escape_action(EscapeContext {
                context_menu_open: false,
                is_cropping: false,
                is_healing: false,
                is_compare: false,
                is_mosaic: false,
                empty_rating_filter: false,
                is_fullscreen: false,
            }),
            EscapeAction::None
        );
        assert!(escape_press_reaches_app(false, false));
        assert!(!escape_press_reaches_app(true, false));
        assert!(!escape_press_reaches_app(false, true));
        assert!(!escape_press_reaches_app(true, true));
        assert!(!widget_popup_owns_event(false, false));
        assert!(widget_popup_owns_event(true, false));
        assert!(widget_popup_owns_event(false, true));
        assert!(widget_popup_owns_event(true, true));
    }

    #[test]
    fn rating_keys_reject_repeat_and_non_digit_shortcuts() {
        assert_eq!(
            rating_assignment_for_key("0", false),
            Some(RatingAssignment::Clear)
        );
        assert_eq!(
            rating_assignment_for_key("4", false),
            Some(RatingAssignment::Set(
                crate::ratings::Rating::new(4).expect("valid rating")
            ))
        );
        assert_eq!(rating_assignment_for_key("4", true), None);
        assert_eq!(rating_assignment_for_key("9", false), None);
        assert_eq!(rating_assignment_for_key("t", false), None);
    }

    #[test]
    fn key_repeat_is_limited_to_continuous_viewer_actions() {
        for key in [
            Key::Character("+".into()),
            Key::Character("-".into()),
            Key::Character("[".into()),
            Key::Character("]".into()),
            Key::Named(NamedKey::ArrowLeft),
            Key::Named(NamedKey::ArrowRight),
            Key::Named(NamedKey::Home),
            Key::Named(NamedKey::End),
            Key::Named(NamedKey::PageUp),
            Key::Named(NamedKey::PageDown),
        ] {
            assert!(repeated_viewer_action_allowed(&key, false), "{key:?}");
        }
        for key in [
            Key::Character("0".into()),
            Key::Character("c".into()),
            Key::Character("j".into()),
            Key::Character("r".into()),
            Key::Character("t".into()),
            Key::Character("u".into()),
            Key::Named(NamedKey::Delete),
            Key::Named(NamedKey::Enter),
            Key::Named(NamedKey::Escape),
            Key::Named(NamedKey::F5),
            Key::Named(NamedKey::F11),
        ] {
            assert!(!repeated_viewer_action_allowed(&key, false), "{key:?}");
        }
        assert!(!repeated_viewer_action_allowed(
            &Key::Named(NamedKey::ArrowUp),
            false
        ));
        assert!(repeated_viewer_action_allowed(
            &Key::Named(NamedKey::ArrowUp),
            true
        ));
    }

    #[test]
    fn space_release_only_unwinds_while_held() {
        assert!(is_space_key(&Key::Named(NamedKey::Space)));
        assert!(is_space_key(&Key::Character(" ".into())));
        assert!(!is_space_key(&Key::Named(NamedKey::Enter)));
        assert!(space_release_must_unwind(
            &Key::Named(NamedKey::Space),
            ElementState::Released,
            true,
        ));
        assert!(!space_release_must_unwind(
            &Key::Named(NamedKey::Space),
            ElementState::Pressed,
            true,
        ));
        assert!(!space_release_must_unwind(
            &Key::Named(NamedKey::Space),
            ElementState::Released,
            false,
        ));
        assert!(space_tap_fits(false, false));
        assert!(!space_tap_fits(true, false));
        assert!(!space_tap_fits(false, true));
    }
    #[test]
    fn exit_requires_the_platform_primary_modifier_without_alt_or_shift() {
        let primary = if cfg!(target_os = "macos") {
            ModifiersState::SUPER
        } else {
            ModifiersState::CONTROL
        };
        for character in ["q", "Q"] {
            let key = Key::Character(character.into());
            assert!(super::is_exit_shortcut(&key, primary));
            for modifiers in [
                ModifiersState::empty(),
                ModifiersState::SHIFT,
                ModifiersState::ALT,
                primary | ModifiersState::SHIFT,
                primary | ModifiersState::ALT,
            ] {
                assert!(!super::is_exit_shortcut(&key, modifiers));
            }
        }
        assert!(!super::is_exit_shortcut(
            &Key::Character("f".into()),
            primary
        ));
    }

    #[test]
    fn primary_modifier_routes_zero_and_one_without_routing_bare_digits() {
        let context = super::EscapeContext {
            context_menu_open: false,
            is_cropping: false,
            is_healing: false,
            is_compare: false,
            is_mosaic: false,
            empty_rating_filter: false,
            is_fullscreen: false,
        };
        for digit in ["0", "1"] {
            let key = Key::Character(digit.into());
            assert!(!super::route_consumed_keyboard_key_with_modifiers(
                &key, context, false
            ));
            assert!(super::route_consumed_keyboard_key_with_modifiers(
                &key, context, true
            ));
        }
        assert!(!super::route_consumed_keyboard_key_with_modifiers(
            &Key::Character("5".into()),
            context,
            true
        ));
        assert!(super::route_consumed_keyboard_key_with_modifiers(
            &Key::Character("k".into()),
            context,
            false
        ));
        assert!(super::route_consumed_keyboard_key_with_modifiers(
            &Key::Character("p".into()),
            context,
            true
        ));
        assert!(super::route_consumed_keyboard_key_with_modifiers(
            &Key::Character("e".into()),
            context,
            false
        ));
        assert!(super::route_consumed_keyboard_key_with_modifiers(
            &Key::Character("p".into()),
            context,
            false
        ));
    }

    #[test]
    fn loupe_key_and_release_require_bare_z() {
        let z = Key::Character("z".into());
        let upper_z = Key::Character("Z".into());
        assert!(super::is_z_key(&z));
        assert!(super::is_z_key(&upper_z));
        assert!(super::is_loupe_trigger_key(&z, ModifiersState::empty()));
        assert!(!super::is_loupe_trigger_key(&z, ModifiersState::CONTROL));
        assert!(!super::is_loupe_trigger_key(&z, ModifiersState::SUPER));
        assert!(!super::is_loupe_trigger_key(&z, ModifiersState::SHIFT));
        assert!(!super::is_loupe_trigger_key(&z, ModifiersState::ALT));
        assert!(super::loupe_release_must_unwind(
            &z,
            ElementState::Released,
            true
        ));
        assert!(!super::loupe_release_must_unwind(
            &z,
            ElementState::Pressed,
            true
        ));
        assert!(!super::loupe_release_must_unwind(
            &z,
            ElementState::Released,
            false
        ));
    }
}
