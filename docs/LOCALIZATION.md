# Localization

viewr bundles its interface catalogs and never downloads language data. The
default preference is System. A user can instead choose English, Spanish,
French, or German in File > Preferences, and the choice applies immediately and
persists in the platform configuration directory.

## Platform resolution

- Windows reads the current user locale through the bounded native locale-name
  API.
- macOS reads the current `NSLocale` identifier.
- Linux checks `LC_ALL`, `LC_MESSAGES`, and `LANG` in that order.
- Region, encoding, and modifier suffixes do not change the primary language.
- An unsupported, missing, or malformed system locale resolves to English.

No locale value is logged, persisted as activity, or sent anywhere. The saved
preference is one validated word. Missing state quietly uses System. Invalid,
oversized, or unreadable state fails to System with path-free recovery guidance.

## Catalog boundary

The bundled catalog covers the primary menu bar, file and folder entry points,
Preferences, file-association entry points, empty-state actions, crop controls,
the main panel headings, the complete first-run, open-status, and Help shortcut
surface, every Trash, permanent-delete, and restore message, the concurrent-work
wait sentences, rating write failures, and the dock, rating, and Undo Trash copy
the chrome projection produces, including its accessible names, crop and Save As
recovery, reload wait reasons, edit-presentation failures, Image Information,
folder sort, top-chrome busy status, Update, Save As overwrite confirmation,
every top-chrome toast and navigation notice, every dialog, panel, crop,
collage, two-up compare, print preview, PDF export, image resize, composition
guide, and Save Path format control with their accessible names, and the
appearance chooser.
Technical detail that an operating system or decoder supplies, such
as the text after "Save failed:", is inserted untranslated into a translated
sentence. The roadmap keeps complete catalog coverage and native
assistive-technology review as open work before localization can be called
complete. Destructive-action copy tells someone whether their file still
exists, so it needs native review before the accessibility and language matrix
is recorded.

Source strings have one catalog lookup boundary in `locale.rs`. Language
selection never branches through platform UI code, and missing catalog entries
fall back to the exact English source string rather than becoming blank.

That fallback is silent by design, so coverage is enforced mechanically instead
of by review:

- Interface literals bind through `tr!`. A literal that is not in the catalog
  fails the build, so new copy cannot ship translated in English only.
- `locale::interface_literals_bind_to_the_catalog` rejects a literal passed to
  `text`, `localize`, `fill`, or `Localized::from_translated_seam` directly,
  which would step around that build check.
- Toasts and navigation notices accept only `Localized`, which is built by
  `Language::localize`, by `Language::fill` for a cataloged template, or by
  `Localized::from_translated_seam` for a seam that takes the language and
  proves its own coverage. An English literal or an ad hoc `format!` passed to
  a toast fails to compile. `fill` substitutes each `{name}` once, never
  rescans an inserted value, and leaves an unknown placeholder visible.
- `ui::every_rendered_text_and_accessible_name_comes_from_the_catalog` renders
  the main view, empty state, in-folder open failure, every dialog, the filtered
  empty state, Spot Heal, crop, and a load failure in a test-only pseudo
  language that brackets every cataloged string. Any visible text or
  accessible name without the brackets fails, except the data exceptions that
  the test names explicitly:
  numbers with universal units, fixture filenames, native language names, the
  product and license names, and platform commands.
- `locale::toast_sources_passed_by_value_are_cataloged` covers the constants
  and folder-scan notices that reach `localize` as values, and
  `locale::every_translation_keeps_its_source_placeholders_and_is_unique`
  rejects a duplicate source or a translation whose placeholders differ from
  its English source.
- Copy that a pure seam supplies as a value cannot use `tr!`, so each such seam
  proves its own coverage by enumerating every string it can emit.
  `shortcuts::every_visible_string_is_cataloged`,
  `curation_state::every_curation_message_is_cataloged`,
  `crop_state::every_crop_message_is_cataloged`,
  `file_coherence::every_coherence_message_is_cataloged`,
  `save_state::every_save_message_is_cataloged`, and
  `edit_state::every_edit_message_is_cataloged` do this. A seam that is
  not yet cataloged has no such test; adding one is how that surface is
  migrated.
- A seam that composes sentences from counts and names also proves the result.
  `curation_state::composed_copy_is_translated_and_fully_substituted` builds
  every message it can produce in all four languages, then requires each
  translated string to differ from its English source and to contain no
  leftover placeholder brace.
  `file_coherence::external_edit_copy_follows_the_selected_language` proves
  the external-edit badge, the short status, and the joined F5 sentence in
  every language. The joined sentence inserts an already translated status
  once, and a value that contains braces stays verbatim.
  `chrome::name_with_shortcut_follows_the_selected_language` proves the frame
  that joins an already translated control name to its shortcut. The shortcut
  is inserted once, and a name that contains braces stays verbatim.
  `ui::context_tool_labels_follow_the_selected_language` and
  `ui::sequence_step_names_follow_the_selected_language` prove the Quick Tools
  label, the context Open With label, and the page, icon, and frame step
  names follow the catalog. The accessible name of a step stays the control
  name.
  `chrome::name_before_shortcut_follows_the_selected_language` proves the
  frame that puts an already translated command name before its accelerator.
  The accelerator is inserted once, and a name that contains braces stays
  verbatim. `ui::file_menu_exit_is_localized_reachable_and_routes_safe_close`
  proves File > Exit uses that frame.
  `save_state::save_success_copy_follows_the_selected_language` proves the
  frame that joins an already translated save phrase to its metadata result.
  Both phrases are inserted once, and a value that contains braces stays
  verbatim.
  `ui::top_rating_position_outside_filter_follows_the_selected_language`
  proves the frame that joins a rating-filter match count to the folder
  total. Both counts are inserted once, and a value that contains braces
  stays verbatim.
  `rating_state::rating_key_names_a_failed_open_and_waits_only_while_loading`
  proves a rating key for a file that could not be opened names that file and
  says to move to a photo. The name is inserted once. A name that contains
  braces stays verbatim. A load that is still running keeps the existing wait
  sentence. The shorter move-to-a-photo sentence is the same catalog entry
  with no file name.
  `ui::failed_open_in_german_and_french_keeps_the_filename_slice` proves the
  default window keeps the filename slice in German, French, Spanish, and
  English while that notice is showing and after it clears. When the full
  sentence does not fit in two lines, the strip shows the shorter sentence.
  When the shorter sentence also does not fit, it truncates and the open
  status yields until the notice clears. The full sentence stays the
  accessible value. A 1600px window keeps the full sentence.
  `chrome::label_with_aligned_shortcut_follows_the_selected_language` proves
  the rating menu joins an already translated choice to its digit shortcut.
  Four spaces stay between them, the shortcut is inserted once, and a value
  that contains braces stays verbatim. The accessible name stays
  `Rating {label}, shortcut {shortcut}`.
  `image_info::megapixel_aspect_label_follows_the_selected_language` proves
  the frame that joins a megapixel count to its aspect ratio. The count uses
  the language's decimal separator, the aspect ratio is inserted once, and a
  value that contains braces stays verbatim.
  `ui::pixel_size_label_follows_the_selected_language` proves the frame for
  ordinary pixel dimensions. Both counts are inserted once, the multiplication
  sign stays between them, and the preview sentence stays the existing catalog
  entry.
  `image_info::file_size_follows_the_selected_language` proves the frames for
  a file size in bytes, kibibytes, mebibytes, and gibibytes. The unit
  abbreviation stays, the count is inserted once, and the decimal separator
  follows the selected language.
  `image_info::aperture_follows_the_selected_language` proves the frame for an
  aperture. The f/ notation stays, the stop is inserted once, and the decimal
  separator follows the selected language.
  `image_info::focal_length_follows_the_selected_language` proves the frame for
  a focal length. The mm abbreviation stays, the length is inserted once, and
  the decimal separator follows the selected language.
  `image_info::exposure_follows_the_selected_language` proves the frames for an
  exact unit fraction and for every other exposure. The fraction is inserted
  once, other times use the language's decimal separator, and a zero or
  missing rational stays hidden.
  `ui::crop_dimension_label_follows_the_selected_language` proves the frame for
  the crop overlay's pixel size. Both counts are inserted once, and the
  multiplication sign and px abbreviation stay. The accessible crop sentence
  stays the existing catalog entry.
  `ui::zoom_percent_label_follows_the_selected_language` proves the frame for
  the zoom percent. The rounded count is inserted once, the percent sign stays
  attached, and the accessible zoom sentence stays the existing catalog entry.
  `ui::dock_side_headings_follow_the_selected_language` proves the section
  headings in the panel position menu. English stays TOOLS and IMAGE
  INFORMATION.
  `image_info::iso_follows_the_selected_language` proves the frame for an ISO
  sensitivity. The count is inserted once, the ISO abbreviation stays, and
  English stays ISO 400.
  `ui::folder_position_follows_the_selected_language` proves the frames for a
  known folder position and for a scan whose total is still unknown. Both
  counts are inserted once, the slash stays, and English stays 1 / 2 and
  1 / .... The same label is what the top strip reserves.
  `ui::format_and_size_follows_the_selected_language` proves the frame that
  joins a format name to its file size. The name and the size are inserted
  once, the format name stays untranslated, and English stays JPEG · 1.0 KiB.
  `ui::animation_frame_label_follows_the_selected_language` proves the
  animation position. Both counts are inserted once, English stays Frame 2 of
  3, and the existing Spanish, French, and German sentences stay.
  `ui::color_and_display_lines_follow_the_selected_language` proves the color
  profile line and the display status line. Each inserted fact is substituted
  once, English stays Color · sRGB and Display · sRGB fallback, and the
  existing translations of those facts stay.
  `ui::exif_count_line_follows_the_selected_language` proves the supported-EXIF
  count. The count is inserted once. One tag uses the singular sentence and
  any other count uses the plural sentence. English for one tag and for seven
  tags stays those existing sentences. Zero stays the separate none-detected
  sentence.
  `ui::privacy_category_line_follows_the_selected_language` proves a present
  privacy category. The already translated category is inserted once. English
  stays Present: location-related data. The French owner sentence keeps its
  apostrophe.
  `ui::folder_sort_menu_label_follows_the_selected_language` proves the View
  menu's folder-sort label. The already translated sort name is inserted once.
  English stays Folder Sort: Latest First. The French sort name keeps its
  apostrophe.
  `ui::current_version_line_follows_the_selected_language` proves the update
  dialog's version line. The package version is inserted once. English stays
  Current version: followed by that version.
  `current_work::wait_sentence_fills_each_half_once` proves a blocked action's
  wait sentence. The running work and the attempted action are inserted once.
  A brace inside either half stays literal. English stays Wait for the folder
  scan to finish before moving this file to Trash. French keeps its apostrophe.
  `chrome::panel_side_label_fills_each_half_once` proves a dock side choice.
  The panel name and the side are inserted once. A brace inside the panel name
  stays literal. English stays Tools: Left. French keeps the space before the
  colon and the apostrophe in Image Information.
  `chrome::undo_trash_accessible_name_fills_each_half_once` proves the Undo
  Trash accessible name. The label and the help sentence are inserted once.
  A brace inside either half stays literal. English stays Undo Trash followed
  by the recoverable-action help.
  `chrome::rating_choice_accessible_name_fills_each_half_once` proves a rating
  choice name. The value label and the shortcut are inserted once. A brace
  inside either half stays literal. English stays Rating 5 of 5, shortcut 5.
  `curation_state::file_count_follows_the_selected_language` proves a curation
  count. One file and every other count use their own catalog frames. The
  status sentence inserts that phrase once. A brace inside the phrase stays
  literal. English stays Moving 1 file to Trash... and Moving 2 files to
  Trash...
  `chrome::rating_filter_choice_fills_each_half_once` proves a rating filter
  choice. The threshold label is inserted once. A brace inside that label
  stays literal. English stays Rating filter: At least 3 and Rating filter:
  Unrated. French keeps the space before the colon.
  `chrome::at_least_filter_status_follows_the_selected_language` proves the
  rating filter menu status. The rating is inserted once. A brace inside the
  rating stays literal. English stays Rating Filter: At least 3. French keeps
  the space before the colon.
  `chrome::rated_status_label_follows_the_selected_language` proves the rated
  status. The rating is inserted once. A brace inside the rating stays
  literal. English stays Rating: 4 of 5. French keeps the space before the
  colon.
  `chrome::rating_of_five_follows_the_selected_language` proves a rating
  value. The rating is inserted once. A brace inside the rating stays
  literal. English stays 5 of 5.
  `edit_state::edit_transaction_failure_fills_the_action_once` proves an edit
  failure. The action is inserted once. A brace inside the action stays
  literal. English stays Undo could not be applied. The image and edit
  history are unchanged.
  `curation_state::operation_failure_fills_the_platform_text_once` proves a
  Trash or delete failure. The platform text is inserted once. A brace inside
  that text stays literal. English stays Trash failed: access denied. Nothing
  was moved. French keeps the space before the colon.
  `curation_state::permanent_delete_name_fills_once` proves a permanent-delete
  confirmation and its success sentence. The privacy-safe file name is
  inserted once. A brace inside that name stays literal. English stays
  Permanently deleted "bad???gpj". This cannot be undone.
  `shortcuts::open_heading_fills_the_subject_once` proves an open-status
  heading. The file name is inserted once. A brace inside that name stays
  literal. English stays Opening night.png. German puts the file name first.
  `chrome::dock_panel_headings_follow_the_selected_language` proves a dock
  section label. The catalog owns the display case. English stays TOOLS,
  SPOT HEAL, and FOLDER PREVIEWS.
  `curation_state::restore_outside_view_fills_each_half_once` proves a clean
  restore outside the open folder. The restored-count clause and the reopen
  reminder are inserted once. A brace inside either half stays literal.
  English stays Restored 2 files; reopen the source folder to refresh its
  view. French keeps a space before the semicolon.
  `curation_state::restore_clauses_join_with_the_catalog_separator` proves a
  mixed restore summary. The clauses join with one catalog separator, and
  the final period stays. A brace inside a clause stays literal. English
  stays Nothing restored; 1 file requires system Trash review; 1 file is no
  longer available for in-app restore. French keeps a space before each
  semicolon.
  `shortcuts::about_shortcut_row_fills_the_action_once` proves an About
  shortcut row. The key chord and the cataloged action are inserted once.
  The two spaces stay in every language. A brace inside the chord stays
  literal. English stays F5 followed by Reload file.
  `image_info::camera_name_fills_each_half_once` proves the camera line.
  The make and the model are inserted once. A brace inside either half stays
  literal. English stays Acme Two. The single space stays in every language.
  A model that already begins with the make stays the model alone.
  `image_info::capture_settings_join_with_the_catalog_separator` proves the
  capture settings line. The settings join with one catalog separator. The
  middle dot and its spaces stay in every language. A brace inside a setting
  stays literal. English stays 1/125 s · f/2.8 · ISO 400 · 50.0 mm. One
  setting stays alone.
  `pages::ico_frames_keep_directory_order_and_match_the_largest_still` proves
  an icon identity. The cataloged position and the pixel size are inserted
  once. The middle dot and the multiplication sign stay in every language.
  A brace inside the position stays literal. English stays Icon 2 of 2 ·
  32×32.
  `ui::platform_identity_fills_each_half_once` proves the About platform
  line. The operating system and the architecture are inserted once. The
  slash and its spaces stay in every language. A brace inside either half
  stays literal. English stays linux / x86_64.
  `ui::fixed_ratio_label_fills_each_half_once` proves a fixed crop ratio.
  The two numbers are inserted once. The colon stays in every language.
  A brace inside either half stays literal. English stays 3:2. The Aspect
  menu keeps its existing sentence around that ratio.
  `image_info::localized_aspect_ratio_fills_each_half_once` proves Image
  Information uses that same ratio frame. The reduced numbers are inserted
  once. The colon stays in every language. A brace inside either half stays
  literal. English stays 3:2 and 16:9.
  `ui::custom_ratio_marks_follow_the_language` proves the custom crop ratio
  marks. Width and height use the active language. English stays W and
  :  H. Spanish uses An and :  Al. French uses L and a space before :  H.
  German uses B and :  H. The hover sentences stay the existing catalog
  entries.
  `ui::catalog_ratio_choices_use_the_shared_frame` proves the crop ratio
  menu's numeric choices. They use the same ratio frame as Image Information.
  English stays 3:2, 4:3, 5:4, 5:3, 16:9, 2:3, 3:4, 4:5, 3:5, and 9:16.
  Free, Original, and 1:1 Square stay their existing entries.

A user-visible sentence has exactly one owner. The empty-state card and the top
status line share `shortcuts::open_status`, and a test asserts they agree in
every language rather than formatting the same sentence twice.

Where a pure projection owns the copy, it translates. `chrome` takes the
language as one more immutable input fact and returns translated labels,
tooltips, and accessible names, so no render site has to remember a lookup that
would silently succeed in English if it were forgotten.

## Adding a language

1. Add the language and its stable preference word to `Preference` and
   `Language`.
2. Map the primary locale subtag in `resolve_locale`.
3. Add a nonempty translation for every catalog entry. A parameterized entry
   keeps its `{subject}` placeholder so the substitution happens after
   translation and the language decides where the name belongs.
4. Verify native language names, menu widths, modal height, accented glyphs,
   keyboard shortcuts, accessible names, and polite status behavior.
5. Complete keyboard-only and native assistive-technology checks on Windows,
   macOS, and Linux using an exact candidate artifact.

Do not translate shortcuts, filenames, metadata values, format identifiers, or
product names. Do translate action names and the explanatory copy that gives
those values meaning.

## Sentences assembled from parts

A sentence built from fragments cannot be translated by translating the
fragments in English word order. Where viewr composes copy, each language owns
the whole frame and each clause carries its own connective, so it can reorder
and inflect freely. The concurrent-work wait sentence is the worked example:
`current_work` holds one template with `{work}` and `{action}` placeholders, a
cataloged name per running operation, and a cataloged clause per attempted
action, selected by the typed `BlockedAction`. A caller cannot pass an English
phrase, because the parameter is an enum rather than a string.
