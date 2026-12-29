# Design

The visual and interaction system for viewr. It is deliberately small, because
the product is: the photo is the hero and everything else earns its place or
disappears. This spec is the converged result of two rounds of design critique
(visual and motion), recorded so implementation has one source of truth.

## Principles

1. The photo is the hero. It fills the frame edge to edge, letterboxed against a
   solid background, with no border radius and no drop shadow. A photo has no
   rounded corners and casts no shadow; anything else reads as "a card on a web
   page," which is the opposite of what we are.
2. Calm, precise, premium. Nothing moves at rest. Optional chrome is quiet,
   docked, explicitly collapsible, and fully hideable from View. Controls do not
   disappear on a timer or compete with the photo. The interface should feel like
   a native instrument, not a web app.
3. Simple surface, deep engineering. The restraint on screen sits on top of the
   rigor in `STANDARDS.md`. Minimal is the visible result of the work, not the
   absence of it.

## Layout

- The empty card always includes a named, editable image or folder path field
  and Open button, alongside native choosers and Paste Path. File > Open Path
  exposes the same input while an image is open. Enter opens the input; normal
  viewer shortcuts never consume its typing. Invalid paths stay editable with
  complete, wrapped inline feedback. This session input is cleared after a
  successful request and is never persisted.
- A chooser returning no path shows neutral recovery guidance. Cancellation
  and an unavailable Linux portal share that native API outcome, so viewr does
  not invent a failure diagnosis. Native choosers are parented to the viewer.
- File > Save Path types a destination while an image is open. The field starts
  with a JPEG name beside the open file, the same name the native chooser
  suggests, and offers quick format extension pills (`JPEG`, `PNG`, `WebP`,
  `BMP`, `TIFF`, and `QOI`) matching the native chooser's format filters. Enter
  saves through the existing destination checks, including overwrite
  confirmation. A chooser that returns no path shows a neutral note and points
  to Save Path without writing a file. The typed destination stays in memory for
  this session and is never persisted.

- The image is scaled to fit the window (aspect preserved) and centered. The
  letterbox area is the solid theme background. Windowed Fit fills the available
  viewport, enlarging a small image without cropping it. View can cap that Fit
  at actual size for the current session, and the choice is not saved.
  Fullscreen Fit always enlarges a small image to the available viewport while
  preserving its complete aspect ratio. Actual Size remains one source pixel
  per physical display pixel in either mode.
- Loading an image never changes the application-window dimensions. The initial
  1000px by 720px logical window, or the dimensions the user chooses by resizing,
  remains stable while image fit and zoom resolve inside its viewport.
- The first window is bounded by the monitor it opens on and placed near the top
  of it. A desktop reserves space no process can query here, so viewr asks for at
  most 90 percent of the monitor's logical width and 70 percent of its height,
  never less than the 640px by 480px minimum, and leaves a 5 percent margin above
  the window. The remaining bottom fifth of the monitor stays free for a taskbar,
  dock, or panel, because desktop furniture is not symmetric and a centered or
  cascaded window would spend that margin in the wrong place. A small display
  therefore opens a smaller window that is fully reachable, and Wayland, which
  does not accept client placement, still gets the bounded size.
- Persistent chrome never overlaps the image. The image fit rectangle is computed
  from the window minus every visible docked panel. Opening, closing, or resizing
  chrome refits and recenters the photo inside the remaining viewport.
- Top bar: a fixed 40px neutral surface with five conventional menus: File,
  Edit, View, Tools, and Help. Each menu title carries 8px of padding on each
  side and no spacing between titles, so titles sit about 16px apart and
  neighboring highlights meet instead of leaving a dead seam for a pointer
  crossing an open menu bar. The right side shows a stable folder counter and
  physical zoom control, where 100 percent means one source pixel per physical
  display pixel. When space permits it also shows filename and dimensions. Filename, dimensions,
  and zoom use dedicated 8px reading gaps rather than inheriting the compact menu
  spacing. Long names truncate with the full value available as a tooltip.
  Ratings without a reader or writer do not add a persistent format-scope badge;
  Edit > Rating keeps that explanation. JPEG rating state and errors stay visible.
  Routine three-second outcomes, including Move to Trash, use this status area
  instead of covering the image. Each status item keeps a fixed allocation, except that in
  windows at least 720px wide the outcome or navigation notice, always drawn
  last, receives all the width the metadata chips and a 120px filename slice do
  not need. It is not widened into that slice when a Preview chip leaves less
  than the usual status cap. A failed open beside a kept image separates its
  status from that notice by the same 8px reading gap. A sticky explanation
  such as a missing-image substitution therefore
  reads whole whenever the window has room. Notices can use two lines
  within the fixed bar height; longer copy truncates with its complete tooltip
  and accessible text retained. A longer menu title does not spend the 120px
  filename slice. When the failed-open rating notice cannot show its full
  sentence in the width that slice leaves, the notice shows the shorter
  move-to-a-photo sentence. When that shorter sentence also does not fit in
  two lines, it truncates in the remaining width and the open status gives
  up its place until the notice clears. The full sentence stays in the
  tooltip and the accessible value. Immersive
  fullscreen and the full-image collage have no top
  chrome, so the same bounded notice temporarily uses their compact overlay.
- Tools: hidden by default for a clean image-first surface. View > Panels or `T`
  shows a 64px docked panel containing only high-frequency image operations:
  rotate, flip, crop, and Spot Heal. Clockwise and counterclockwise use directional
  arc arrows; horizontal and vertical flip use mirrored shapes around the changed
  axis; crop uses intersecting corner marks; Spot Heal uses a bandage and repair
  spark. Each remains a named accessible button with its shortcut in the tooltip.
  The vector chevron collapses the panel to a 44px rail.
  View > Panel Position docks it on either the left or right. Save and destructive
  actions remain in File so the tool surface stays calm.

![viewr displaying the Quick Tools and Image Information panels beside a photo](screenshots/viewr-tools-example.png)
- Folder Previews: hidden by default. When a folder contains multiple images,
  View > Panels or `G` shows a 112px docked thumbnail strip with the current item
  identified. Its chevron collapses it to a 44px bottom rail.
  Thumbnails decode only while the panel is visible and expanded. The strip stays
  bounded to four neighbors on either side.
- Full-Image Collage: View > Full-Image Collage, Up, or `Shift+G` replaces chrome
  with complete, uncropped photos from the active rating projection. The first
  level shows up to 4 photos around the selection, the next up to 9, and the
  densest up to 12. A further Up stays on that page. Down steps back one level
  and, from the 4-photo page, opens the focused photo. Enter or a click opens
  it from any level. A short tail still fills that count from the photos just
  before it. Paging from the first photo keeps fixed groups, so the last
  12-photo group can be short. Actual photo aspect ratios determine justified
  row breaks and tile sizes, so a 3:4 photo occupies a 3:4 tile and narrow
  gutters replace equal-cell letterbox space. It prepares complete,
  aspect-preserving display images for large photos and uses the native color
  and mipmapped GPU path. It does not call the thumbnail generator, crop
  photos, show filename cards, or retain album state. Left and Right select a
  ready photo. Page Up and Page Down move between groups of the current level.
  Delete stays in the group. Escape or `Shift+G` returns without changing the
  single-photo selection unless a removal already selected a surviving photo.
  Complete photos reflow as they become ready. Tile-local scaling may enlarge
  a complete small source to its aspect-ratio tile. Windowed single-photo Fit
  also fills the frame unless the session cap is on. Opening a selected photo
  loads its full-resolution source. The current full decode and collage
  display images share a 640 MiB transient cache budget. If admission still
  fails, the status says how many fit safely.

![viewr displaying a 4-photo Full-Image Collage of synthetic landscapes](screenshots/viewr-collage-example.png)
- Two-up compare (`Shift+C` or View > Two-Up Compare): a transient side-by-side
  focus check for near-duplicate photos, enterable from single-photo view or
  collage when at least two matching photos exist. Both panes share linked zoom
  and pan inside the existing 640 MiB transient cache budget with no new disk
  storage. Identical dimensions stay pixel-aligned at 100% and all zoom levels;
  different dimensions align by relative normalized position and state that in
  the bottom status bar. Each JPEG pane reports its rating or the reason a
  rating is unavailable. When the badge is too wide, the filename moves to
  a separate line. The accessible name retains the filename and the rating
  description uses the selected language.
  `Tab` and `Shift+Tab` switch focus between left and
  right panes, `Left`/`Right`/`Page Up`/`Page Down`/`Home`/`End` and mouse
  Back/Forward step the focused side, `1`-`5`/`0` rate the focused side through
  the fail-closed XMP write path, `Delete`/`Shift+Delete`/`U` trash,
  permanently delete, and undo, `Ctrl/Cmd+C` copies the focused photo, `Space`
  or `Ctrl/Cmd+0` fits, `Ctrl/Cmd+1` shows 100%, double-click toggles Fit/100%,
  `+`/`-`/wheel, trackpad pinch, and drag zoom and pan both panes together,
  `Enter` or `Down` opens the focused photo, `Shift+G` switches to or returns
  to full-image collage, and `Escape` (or `Shift+C`) returns to the previous
  view (single photo or collage). If removals leave fewer than two matching
  photos, compare exits cleanly to the surviving photo (or back to collage when
  entered from collage). Edit tools (Crop, Spot Heal, rotate, and flip) are
  refused with a status notice while compare is active.

![viewr displaying Two-Up Compare side by side at linked pixel-aligned zoom](screenshots/viewr-compare-example.png)
- Image Information: an optional 304px panel contains file facts, an RGB and
  Rec. 709 luminance histogram with clipped shadow/highlight percentages, and
  the explicit export-privacy checkbox. Above 262,144 pixels the histogram
  estimates the distribution from 262,144 evenly spaced intervals. Varying
  the sample position within each interval avoids repeatedly measuring the
  same stripe of a regular pattern. Fully transparent samples are excluded.
  Its Source Privacy section reports
  bounded EXIF tag and
  risk-category presence without displaying raw sensitive values, and states that
  the limited scan cannot prove other metadata or hidden pixel data is absent.
  Its last line states the opened image's measured local decode time, rounded
  to 0.1 ms, names the sandboxed worker or this process, and says decoding
  used no network, as static muted text.
  View > Panels or `I` toggles it, and
  View > Panel Position independently docks it on the left or right.
- Optical culling inspection: `E` (or View > Exposure Clipping) toggles static
  diagonal clipping zebras directly in the GPU fragment shader (red for
  highlights at 254-255, blue for shadows at 0-1) in single-image view and
  Two-Up Compare without idle redraws. `P` (or View > Focus Peaking) runs a
  3x3 GPU Sobel edge detector on perceptual luma and highlights sharpest edges in
  green. Holding bare `Z` snaps to cursor-anchored 100% (or 200% when already
  at actual size) with a lightweight top-center `Loupe` pill, restoring the
  saved zoom and pan on release, focus loss, or mode exit (`Ctrl/Cmd+Z` remains
  Undo Edit).
- View > Panels renders `T`, `G`, and `I` as right-aligned accelerators on selected
  menu buttons. The same shortcuts are included in accessible menu output; no
  hover is required to discover them.
- Empty and loading states use an opaque themed card with tested AA text contrast.
  They remain readable on black, gray, white, and theme-driven image backgrounds.
  The empty state explains drop, ambient sibling browsing, and explicit session
  folder selection without adding a confirmation step. Opening names the selected
  file. A failed open keeps one short sentence. Retry appears only when a later
  try can succeed, and Image Information keeps the decoder's own line. A failed
  open while a folder is already open keeps that folder position in the top bar.
  When no photo is on screen, the same sentence is a compact notice without
  Open File, Open Folder, or Paste Path. When a later photo exists in the active
  view, it says to press Right. A photo already on screen stays there, and the
  failure stays in the existing top-bar status. Opening a folder selects the
  first file that is not a deferred camera RAW photo. When every file is
  deferred, the folder stays on the first file. A DNG, CR2, CR3, NEF, ARW, RAF,
  ORF, or RW2 then shows its embedded preview when one exists; otherwise it
  shows the notice. Page
  controls stay off for those files, because a sensor IFD is not a page.
  The startup
  card's measured geometry is stable across unchanged frames, so no resting
  content drifts vertically.
- Crop mode: GPU dims outside the live UV rect to 45 percent brightness. egui draws
  a precise border, selectable composition guide overlays (`Off`, `Rule of
  Thirds`, `Golden Ratio`, `Golden Spiral`, `Golden Triangles`, `Diagonals`,
  and `Center Crosshair`), a Horizon Straighten slider (`-45` to `+45` degrees)
  that shrinks the selection to the largest inscribed rectangle with linear
  Catmull-Rom export, eight visible pointer handles, exact output
  dimensions, a compact aspect popover, a guide selector with orientation flip,
  and Apply/Cancel. The popover groups Free, Original, 1:1, landscape and
  portrait photo/video ratios, plus numeric custom width and height. A swap
  control reverses the active ratio. Esc cancels; Enter applies. `K` cycles
  guides and `Shift+K` flips orientation across both Crop mode and normal image
  view (selected via View > Composition Guide; `O` remains Open file).
- Zoom is focal-point anchored (pixel under cursor stays put). Trackpad pinch
  gestures, trackpad pixel deltas, and wheel detents are all supported.
- Image view defaults to the hand tool: the resting cursor is Grab and left-drag
  pans directly, with Grabbing during the drag. Windows uses outlined open and
  closed hand silhouettes inside a 24 logical pixel cursor canvas, rasterized at
  the window's display DPI; macOS and Linux keep their native hand cursors. Crop and Spot Heal explicitly
  select editing gestures. Space held + drag temporarily pans in either tool,
  including over crop handles; releasing Space restores the edit tool. Space tap
  without drag resets fit. Fit clears zoom and pan only; rotation, flip, and an
  in-progress crop stay. Chrome keeps its own pointer behavior.
- Fullscreen (`F` or `F11`) starts at Fit and refits on return to the window.
  It is immersive: the top bar and docked panels hide, and
  the photo uses the whole window. Stored panel flags are unchanged, so exiting
  restores them. Spot Heal still docks its inspector while it is active. Escape
  closes a context menu, then cancels crop, then leaves Spot Heal, then leaves
  two-up compare, then leaves the full-image collage, then clears an empty
  rating filter, then exits fullscreen. Chrome does not reappear on a timer
  or mouse move.

## Language

- File ends with Exit, or Quit viewr on macOS. Ctrl+Q or Cmd+Q requests the
  same close as the native window control, including while a popup owns focus.
  Active rating, Save As, and curation writes finish through the existing close
  policy before the window exits.
- File > Preferences follows the operating-system language by default and offers
  explicit English, Spanish, French, and German choices. The choice applies live
  and is stored as one validated word through same-directory atomic replacement.
- Every catalog is compiled into the application. Language selection performs no
  network access, background update, activity recording, or image inspection.
- Unsupported system locales and uncataloged copy use the exact English source
  string. The compiled English, Spanish, French, and German catalogs cover all
  user-visible navigation, preference, dialog, status, recovery, metadata, and
  editing copy including accessible names, enforced by a pseudo-language render
  test. Native-speaker review of the catalogs remains open.
- The platform-specific resolution and contribution contract are in
  [Localization](LOCALIZATION.md).

## Color

- View summarizes the selected preference as Appearance: System, Light, Dark, or
  Console, then offers those four choices. System follows live
  operating-system changes. Explicit Light and Dark also update native window
  decoration. Console uses a near-black canvas, green phosphor-inspired chrome,
  and monospaced interface type. One validated appearance word is remembered in
  the platform configuration directory through same-directory atomic
  replacement.
- The Appearance chooser exposes one concrete outcome line per radio choice.
  System reports the effective Light or Dark mode while it is active; Console
  identifies itself as the green-screen look. A scope line states that appearance
  changes app chrome and the default canvas, not decoded image pixels, and that
  Image Background overrides the canvas independently. The same complete text is
  the radio's accessible name.
- No preference is the quiet System default. Invalid, oversized, unreadable, or
  unavailable saved state also uses System but produces one semantic, path-free
  startup toast: `Could not restore saved appearance. Using System.` Selecting an
  appearance replaces rejected state when writable; startup never repairs it
  automatically.
- Every appearance owns a complete token set for panel, raised and pressed
  surfaces, borders, primary and secondary text, active state, and text on the
  active state. Standard widgets and custom-painted controls use the same tokens.
  Contrast tests enforce WCAG AA for the Light, Dark, and Console palettes,
  including secondary text such as menu shortcut hints.
- While Appearance is System and the operating system asks for more contrast
  (a Windows contrast theme, macOS Increase Contrast, or the desktop portal's
  high-contrast preference on Linux), viewr resolves to a high-contrast palette:
  white on black on a dark theme, black on white on a light one. Its text,
  controls, and outlines meet WCAG AAA (7:1). An explicit Light, Dark, or
  Console choice stays the user's choice. The setting is read again when the
  window regains focus or the operating-system theme changes, and is never
  stored.
- The interface follows the operating-system text size (Windows Text size, the
  GNOME text scaling factor through the desktop portal) from 100 to 225 percent
  on top of the display scale. Image pixels and image zoom are unaffected. The
  enlargement is limited to what keeps at least the 640 by 480 point layout
  available, so larger text never pushes a menu or control out of reach; it
  grows to the requested size as the window grows. macOS has no system-wide text
  size for AppKit apps, so there the display scale alone applies.
- The default image background follows the resolved appearance. Dark uses deep
  ink `#0B0E14`; light uses `#F4F5F7` rather than pure white so bright photos
  retain an edge; Console uses `#010502`. View also offers explicit black,
  neutral-gray, white, and a session-only checkerboard, independently of
  chrome. Checkerboard is not saved. Solid choices replace the clear color.
  Checkerboard keeps the theme clear color in the letterbox and paints an
  8-logical-pixel screen-space pattern only under each image rectangle, so
  zoom does not change the cell size. Dark uses `#1A1D24` and `#232731`,
  Light `#E6E8EC` and `#F4F5F7`, Console `#05100A` and `#0B1A10`. High
  contrast uses two neutrals near its canvas, not the accent. Palette,
  inspection, and checker RGB values are decoded to linear values before the
  sRGB surface encodes them; alpha is kept unchanged.
- Dark mode retains accent amber `#F7A845`. Light uses a darker amber that remains
  legible on a bright panel. Console uses phosphor green. In every theme, the
  accent marks active or affirmative state only, never decoration.
- Opaque images use an sRGB GPU texture, replace blending, and the existing
  mip chain, so a fully opaque JPEG keeps today's display bytes. When any
  source alpha byte is below 255, a display-only buffer is premultiplied in
  linear light, uploaded to a linear RGBA16F texture where supported and
  within budget (otherwise linear RGBA8), and drawn with
  premultiplied blending over that background. Stored pixels and Save As stay
  straight and unchanged. CPU tests prove the premultiply, a partial-edge
  linear reference, and that fully transparent RGB does not tint the preview
  or a folder thumbnail. A hardware screenshot of the blended frame was not
  collected. Image Information adds `Transparency: yes` only when the decoded
  image has an alpha byte below 255. A bounded embedded RGB ICC profile is
  converted to sRGB before upload; Image Information reports
  conversion or fallback status. The window's display identity is tracked, and
  Image Information reports the sRGB swapchain as operating-system managed, as
  a display profile applied on an unmanaged path, or as a fallback. Unmanaged
  X11 without a unique screen assignment or admitted profile uses the
  fallback. Unknown Windows Advanced Color state also reports fallback.
  Returning focus checks for profile changes on the same display. Print
  Preview applies the same display transform after any soft proof. A first-open decode failure uses the same sentence as
  the card. It names Retry only when a later try can succeed, and it does not
  claim a previous image remains visible when the canvas is empty.
  This is correct for the current SDR working path, not a claim of preserved
  wide-gamut values, CMYK profile handling, or HDR presentation. Those remain
  later roadmap items.

## Typography and icons

- Standard appearances prefer installed platform interface fonts: Segoe UI
  Variable, then Segoe UI on Windows; San Francisco, then Helvetica on macOS;
  Adwaita Sans, Inter, Noto Sans, then DejaVu Sans in common Linux font locations.
  Regular variable faces use weight 400 and optical size 14 for compact chrome.
  Console prefers Consolas, Menlo, or Adwaita Mono/DejaVu Sans Mono and keeps
  monospaced interface type. The bounded font list is read once at renderer
  startup, with an 8 MiB ceiling per file, regular-file and font-validity checks,
  and the bundled egui fonts kept as glyph and missing-font fallbacks. No fonts
  are downloaded or redistributed, and no font directories are crawled.
  Filename type is about 13.5 logical pixels; counters are about 12.5 pixels.
- Console's phosphor accent is a restrained `#7CC991`, with softer `#ADD8B7`
  primary text, dark green control surfaces, and a 1.5 pixel collage selection
  outline. Crop handles draw as 6 pixel squares while retaining 20 pixel drag
  targets.
- Icons: single consistent stroke weight (~1.75px at 24px), rounded joins, drawn
  on a 24px grid. Icon-only buttons with tooltips, except the zoom value.

## Motion and interaction

The current interface uses immediate state changes. It does not claim transition,
inertia, or reduced-motion behavior that has not been implemented and tested.

### Navigation (the most-touched interaction)
- Folder scans use descending file modification time by default, with natural
  filename order as the stable tie break. A JPEG rating write restores the
  file's previous modification time, so that photo stays in this order. Digit
  runs compare by value, and the same value keeps the shorter run first, so
  `img2` stays before `img02` and `img10`. Names that differ only by case stay
  adjacent in byte order. The order does not follow the order the directory
  was read. A file whose name
  starts with `._` is an AppleDouble sidecar copied beside a photo, not another
  image, so folder membership skips it. Opening that path explicitly still
  attempts to decode it. View > Folder Sort can switch the open
  folder to natural filename order without losing selection, rating state, or the
  active rating projection. The choice becomes the default for future folders and
  launches, and File > Preferences exposes the same selected radio group. A current
  viewr association launch supplies the selected
  file, so that image remains current, but does not supply one portable
  Explorer, Finder, or Linux file-manager active-sort value. Windows packaged
  activation has a separate neighboring-files query contract that current public
  builds do not consume. The menu states the current boundary instead of claiming
  to follow unavailable launch state.
- Default is an instant texture swap, no crossfade. Held arrows during rapid review
  must never fight an animation.
- Reversing to a pristine frame that is still presented cancels the abandoned
  replacement and settles without another decode or texture upload. Once a new
  frame from a move within two positions is presented, the just-left pristine
  source decode can remain in the existing bounded neighbor cache for a normal
  immediate cache hit. Larger jumps, crop and Spot Heal results, animation
  playback frames, explicit-Reload state, and over-budget or evicted images use
  the normal loading path.
- A prefetched cache hit replaces the texture immediately. On a cache miss,
  reload, or failed replacement, the last good image and its filename remain
  visible while the selected folder position advances. Loading and failure status
  names the selected target by a bounded, path-free filename; the visible
  filename, dimensions, and zoom remain attached to the pixels on screen. Crop
  preview preparation uses separate copy, and immediate reuse or a full-resolution
  cache hit emits no loading state. Source-load preview or upload failures stay in
  the existing durable Retry flow. Target status is width-capped, contracts
  further at the minimum window width to preserve separate menu and playlist
  controls, and exposes its bounded full text when elided. A
  coexisting visual toast is not a second live region. There is no
  black/background flash, shimmer, slide, crossfade, or edge bounce.
- File > Reload File (`F5`) bypasses the decoded-neighbor cache and reads the
  current path again. It resets in-memory view edits only when the action is safe,
  retains the last good frame during decode, and exposes Retry when a later try
  can succeed.
- File and the image right-click surface expose Open With.... The action uses a
  native user-mediated chooser for the exact accepted source and never
  constructs a shell command or stores an editor preference: Windows
  `SHOpenWithDialog`, macOS application picker plus NSWorkspace, and Linux
  desktop-portal OpenURI with `ask`. Compact help explains that the original
  metadata is included, unsaved viewr edits are not, and the chosen app can
  modify the source. When that app changes the file, viewr reloads it if an
  in-progress or applied crop, heal, rotate, and flip are idle; otherwise a
  path-free status asks for `F5`. A missing path keeps that last good frame
  with a durable status. A rename follows the same object in the folder list.
  Cancellation and launch failure are distinct. Explicit file, folder, and
  filmstrip browsing cancels pending source verification before changing the
  selection, so a superseded native chooser cannot appear later. A session
  watcher also observes the current file and folder without writing history.
- Right-click and Edit > Copy copy the on-screen image, including unsaved
  rotation, flips, applied crop, and Spot Heal. Ctrl+C or Cmd+C does the same
  when a text field does not own the keys. An image larger than 33554432
  pixels stays uncopied and explains why.
- A folder entry can disappear after enumeration but before its first
  presentation. viewr requires matching absence observations from the decode
  worker and event loop before removing that unpresented selection, then advances
  to the entry that filled its selected-sort slot. If none remains installed, a
  fresh bounded parent scan opens the first surviving image. Scan limits and
  failures stay visible and Retry repeats both operations without discarding the
  prior absence fact. Empty catalogs expose neither a fictional selection nor an
  Escape-cleared rating projection. This does not reuse the rule for a presented
  file: current-file deletion keeps the last good frame and remains owned by the
  session watcher.

### Zoom and pan
- Wheel zoom is focal-point anchored: the pixel under the cursor stays under the
  cursor within the reachable-image bounds. Only a move that would lose the
  reachable portion of the image is constrained.
- Zoom steps are geometric (x1.15 per wheel detent). Trackpad pixel deltas map to
  bounded continuous steps. `Ctrl/Cmd+0` fits, `Ctrl/Cmd+1` selects exact physical
  pixels, and `+` or `-` zooms around the image-safe viewport center.
  The percentage in top chrome opens the same Fit, Actual Size, Zoom In, and
  Zoom Out actions. It stays visible at 640 by 480, supports keyboard focus,
  Enter to open, and Escape to dismiss, and has a translated accessible name.
- Pan follows the pointer directly with no inertia or rubber banding. It is the
  default image interaction. Holding Space temporarily selects pan in Crop and
  Spot Heal; tapping Space without dragging resets fit. Double-click toggles Fit
  and Actual Size. A drag cannot become the first click of that toggle. Mouse
  Back and Forward buttons browse the folder. Help lists these mouse gestures
  alongside the keyboard controls.
- A pan stops before the image becomes unreachable. At least 32 logical pixels
  of each image axis remain inside the image-safe viewport; an axis smaller than
  that stays fully visible. Window resizing, dock changes, rotation, and zoom
  recheck these limits. Fit remains a one-action return to the centered view.
- Key auto-repeat is reserved for continuous navigation, Crop nudging, page or
  frame stepping, and zoom. Dialogs, toggles, transforms, Escape, reload, delete,
  and undo or redo run once per physical key press. One held Escape therefore
  cannot dismiss several layers of the documented close order. A widget menu
  consumes Escape before Crop, Spot Heal, two-up compare, the full-image
  collage, an empty rating filter, or fullscreen.
- A Save As confirmation, first-write rating disclosure, Update dialog, About
  dialog, Keyboard Shortcuts modal, Preferences dialog, or Default Image Viewer
  guide owns the complete UI action batch as soon as it opens. Only that modal's
  confirmation, cancellation, or close action may run from the batch, and normal
  dispatch remains blocked until the modal closes.

### Ratings and folder filter

Ratings are implemented for the deliberately narrow writable profile defined by
`docs/RATINGS.md`. Ordinary, identity-bound JPEG files with supported metadata
are writable on Windows, macOS, and Linux. Unix sources with extra hard links,
and unsupported containers, remain visibly read-only.

- The source image is the only durable rating record. viewr writes standard
  embedded 0-to-5 metadata after one explicit disclosure per session and does not
  create a database, sidecar, alternate stream, timestamp, or activity record.
  A pending first-write assignment is bound to both the selected path and the
  presented frame. Navigation or source refresh cancels it, confirmation repeats
  the complete foreground-work and path preflight, and disclosure consent is
  recorded for the session only after the writer starts.
- In normal viewing mode, `0` clears a rating and `1` through `5` assign it. Fit
  Image to View and Actual Size move to the primary modifier plus `0` and `1`.
  Numeric input, menus, popups, modals, Crop, Spot Heal, and key repeat always win
  over rating shortcuts.
- Edit owns rating assignment. View owns the session-only minimum-rating filter.
  The current textual rating and any active filter remain visible outside menus.
  Rating assignment does not wait for bounded folder rating discovery. Discovery
  fills only entries that are still loading, so a scan that observed the previous
  value cannot replace a value written while it ran. Filter controls remain
  available during discovery so the user can cancel it by showing all images.
- Browsing continues while a rating write finishes, so rate then advance never
  waits for the file to be replaced. Only a request that would decode the file
  being written waits for it: returning to that image, or opening the full-image
  collage. Other commands still wait for the write to settle.
  When no image matches the filter, Escape or folder-navigation keys restore All
  images instead of doing nothing.
- One canonical folder catalog in the selected session order owns Trash and Undo
  positions. A filter derives visible indices for navigation, Folder Previews,
  and prefetch.
- Unsupported, malformed, conflicting, read-only, changed, or unsafe sources stay
  untouched and expose fixed recovery copy. No persistence fallback exists.

### Delete and undo
- `Delete` moves only the currently displayed file to the operating-system Trash.
  In the full-image collage, that is the focused ready photo. File > Move to Trash
  exposes the same action. `Shift+Delete` permanently deletes that same focused
  photo after confirmation. Collage stays open after a removal; `U` still
  restores. There is no bare-letter shortcut,
  mark state, review mode, or batch-trash action. Destructive intent therefore
  stays attached to a conventional key and a visible current target.
- Accepted pixels retain their exact open source handle through foreground,
  worker, animated, prefetched, cropped, and edited presentation. Trash runs only
  when the pathname still identifies the retained source that supplied accepted
  pixels.
  A missing, replaced, linked, or unverifiable entry fails closed without changing
  playlist or Undo state. Once the background file operation is accepted, the
  surviving neighbor begins presentation immediately while the operating system
  finishes the move. Neighbor decodes already in memory stay there; a later
  folder membership refresh does not throw them away and does not lock Trash or
  navigation behind "Wait for the folder scan to finish". The folder counter
  drops as soon as Delete is accepted. Deleting the opened file before the
  sibling list arrives still installs the remaining files. Speculative neighbor
  work waits until the selected image is on screen. If that neighbor becomes fully presented
  before the first move finishes, another Delete accepts it into a bounded
  application queue and advances again. Platform Trash calls and receipt capture remain serialized, so
  exact source and Undo evidence cannot race. A selected image that is still
  loading is never queued, and the shortcut reports that it must finish opening.
  A cache hit still waits for the first rendered frame in single-image view.
  If a reduced JPEG preview remains after a failed full decode, both Trash
  and permanent delete require a successful reload or a different selection.
  Success then reconciles the canonical playlist and shows a
  three-second non-blocking notice in top chrome instead of over the image. A
  failure leaves the source in the playlist without pulling the user away from
  the neighbor already shown. If the next worker cannot start, viewr restores
  the unsubmitted photos to the playlist in reverse removal order. One status
  announcement counts both the failed submission and the untouched queue.
  `U` owns the latest safely recoverable Trash
  action. Windows and Linux identify each move by its
  sole new Trash item identifier only when that item's native identity matches the
  live accepted-source handle; macOS uses the exact resulting URL with the same
  handle. On Windows, a Recycle Bin name that hides the extension still identifies
  that item, and Undo restores the original filename. Restore repeats the identity
  check and never falls back to an older item with the same original pathname.
  Restore then makes a later platform move using the checked identifier on
  Windows and Linux or checked Trash URL on macOS, so
  this final boundary is narrow but is not a handle-bound transaction against a
  hostile concurrent swap.
- File > Undo Trash does not expose filenames, paths, or history. Its label stays
  generic while restore work is active or its result is uncertain.
- A successful move without an exact in-app receipt remains recoverable through
  the system Trash and preserves any previous valid `U` action. Permanent delete
  never replaces or clears that prior Trash action, and its success copy explicitly
  separates the non-recoverable deletion from the older action still assigned to
  `U`.
- Restore transfers exact native inputs to one typed worker. The top bar shows a
  polite operation state while playlist, edit, and destructive actions wait;
  zoom, pan, panels, and appearance remain responsive. A normal close request
  changes the status to finishing, then waits for result reconciliation and worker
  join. The design offers no false percentage or cancel control. Spawn failure
  keeps state unchanged; result-channel loss keeps the receipt and directs system
  Trash review through durable, operation-bound polite status. Unresolved restore
  recovery disables a new Trash move until `U` produces a typed reconciliation,
  preventing newer receipt ownership from replacing an uncertain action.
- Foreground reload, preview preparation, crop, Save As, an active Spot Heal
  stroke, or a heal worker owns current state. A running Trash move is the one
  exception for another fully presented Trash submission. Permanent delete,
  restore, and every other conflict wait instead of racing that work. Keyboard
  shortcuts give a specific visual wait
  reason. Restore retains only transient and resolvable receipts for `U`. Missing
  exact items end the in-app retry; ambiguous, unsupported, and invalid receipts
  direct the user to system Trash review without claiming that `U` can help.
- During Crop, `X` remains the crop-ratio orientation shortcut.
- Permanent delete verifies the retained accepted source before showing its
  bounded control-safe and quote-safe filename, labels its affirmative action
  Delete permanently, and labels the alternative Cancel. After confirmation it
  verifies the same source again immediately before deletion; a confirmation-time
  replacement remains untouched and receives fixed recovery guidance.
  Platform Trash and restore failures cross a fixed path-free category boundary
  before entering interface copy or operator diagnostics.

### Volume-local Trash

These checks apply from v0.8.14 onward. Opening an image
does not establish that its volume supports Trash. A locked drive must
already be accessible to the OS. viewr never unlocks drives, detects
encryption or treats a drive name as proof of protection.

- Linux writes the freedesktop receipt in a private Trash on the source
  mount. Both moves use exclusive rename. A name collision during Undo
  leaves the existing file alone. Missing mount information, redirected
  Trash directories and unsupported rename operations can prevent a move.
- Windows checks the retained file, parent and drive root against the same
  volume GUID and queries the Recycle Bin. Unsupported remote paths and
  mounted folders with a different underlying volume are refused.
- macOS resolves the system Trash for the source volume. On other volumes
  viewr requires an accessible private Trash and an exclusive rename.
  Finder Put Back may be unavailable there. Use Undo in viewr or move the
  file out of Trash manually.

If a file is busy, close the other app and retry. If the volume is
read-only or lacks a supported Trash, leave the file in place. Delete
never retries as permanent deletion. If a provider loses contact during
a move, check the folder and system Trash before restarting viewr.
Until restart the app blocks further removals. You can still use an
earlier valid Undo while reviewing the outcome.

### Crop
- Enter crop mode with `C` or select Crop from the Tools panel. Crop immediately
  dims outside a centered default rectangle. The aspect popover provides Free,
  Original, 1:1, 3:2, 2:3, 4:3, 3:4, 5:4, 4:5, 5:3, 3:5, 16:9, 9:16, and a
  numeric custom ratio. Landscape and portrait choices are grouped, and the swap
  control reverses any fixed choice without reopening the popover.
- Crop begins with a usable centered selection, so it never requires a pointer.
  Arrow keys move the selection; Shift plus an arrow resizes it; holding Ctrl
  (or Option on macOS) uses a fine adjustment step; Enter applies; Esc cancels. Locked aspect ratios remain
  locked during keyboard resizing. Rotate and flip remain available until Apply
  begins; rotation refits the idle selection to its visible output ratio. A live
  pointer drag remains exclusive, and entering Crop waits for folder scanning,
  source verification, and unfinished Spot Heal work.
- Pointer drag on the interior moves the selection, the eight handles resize it,
  and a drag outside redraws it. Exact source origin and output-pixel dimensions
  are visible and published to the accessibility tree. Fixed ratios describe the
  visible exported orientation, so selecting 16:9 after a 90-degree rotation still
  produces a 16:9 output. Confirming applies the crop at full decoded resolution
  off the UI thread. The attempt carries the exact selection, view, paused
  animation state, source generation, and decoded-image identity until renderer
  presentation succeeds. Compute, preview, or renderer failure leaves original
  pixels unchanged and restores the same selection for Enter-key retry. A source
  change cooperatively cancels obsolete row copying and never restores stale
  state. After a failed image load or Reload, crop entry and Apply stay blocked
  until Retry succeeds, so retained last-good pixels cannot become a new edit
  source. Save As stays unavailable until a visible Crop selection is applied or
  canceled, so the exported pixels cannot silently omit an unapplied selection.
  Esc cancels crop before it can affect fullscreen state.

![viewr displaying Crop mode with Rule of Thirds composition guides and Horizon Straighten controls](screenshots/viewr-crop-example.png)

### Source animation

- GIF, WebP, and APNG timing is content, not decorative interface motion. Frames
  are bounded in count and bytes, honor container delay and loop behavior, and can
  be paused or resumed from Image Information. `[` and `]` step one frame without
  wrapping and pause timed playback first.
- Navigation and a successfully presented crop deterministically stop or discard
  playback state tied to the old source. A failed crop restores the paused
  playback and pending auxiliary ownership it captured. Rotation, flips, and
  pixel edits are applied consistently to each displayed frame. A late animation
  decode cannot replace a newer image.

### Substitution notices

- Routine outcome toasts clear after three seconds. A saved or cleared
  rating also clears when the visible photo changes, so that sentence does
  not stay beside the next photo. A rating that finishes after the view has
  moved on does not place the sentence on the later photo. A folder-scan
  outcome that explains which image is on screen, such as a requested image
  that is no longer available so viewr opened the first photo it can show,
  or browsing limited to one file, stays in the top status until the user
  navigates, opens another source, or a newer message replaces it. When the
  other photos cannot be shown, that notice says so and stays while the
  previous photo remains on screen.

### Source pages

- Multi-page TIFF and multi-size ICO are documents, not animations. They reuse
  the bounded sequence model, never auto-play, and may differ in size. Image
  Information and View expose Previous/Next with `[` and `]`. TIFF identity is
  Page N of M. ICO identity is Icon N of M plus pixel size, starting on the
  already-presented largest still. The top status shows the same identity beside
  the folder position at every window width, flanked by previous and next step
  buttons that disable at the first and last page, so a page turn is
  discoverable without the shortcut. An in-progress crop or Spot Heal refuses a
  page change instead of destroying the edit. A dimension change refits.

### Spot Heal

- Enter with `J`, Edit > Spot Heal, or the Tools icon. The temporary inspector
  docks beside Tools on the selected left or right edge and reserves viewport
  space. It never floats over the photo.
- The inspector exposes brush radius, feather, Refresh Source, Undo, Redo, and
  Done. A translucent brush mask and dual-contrast cursor ring are the only
  elements drawn over the image. Undo and Redo work while the idle tool remains
  open. `/` advances to the next ranked source only after the current stroke has
  finished and only when a distinct alternate patch exists, so a refresh cannot
  discard collected input or present an enabled no-op. Entering Spot Heal waits
  for folder scanning and source verification; switching to Crop cannot discard
  a live stroke. Stroke entry and Refresh Source wait for any other foreground
  owner, and radius and feather controls stay fixed while a stroke is collected.
- Drag over one small blemish and release to repair it off the UI thread. The
  solver ranks up to eight spatially distinct clean sources using robust boundary
  color, local tone, and edge-gradient agreement. The selected patch receives a
  bounded per-channel tone adjustment before feathered compositing. If no clean
  translated source fits, a distance-ordered directional fill continues local
  gradients instead of repeatedly averaging a flat blur. The source file remains
  untouched; Save As is the only edit-persistence path. A successful repair says
  that the change is in memory and names Save As, and the top status keeps a quiet
  non-live explanation that Save As writes a copy after the three-second success
  notice expires. A successful export names an edited copy when applicable.
- Repair, undo, and redo apply decoded pixels and present the same bounded patch
  before committing history or success copy. If patch presentation is
  unavailable, full-texture presentation is attempted. If both fail, exact
  inverse pixels are restored and history remains unchanged. An internal inverse
  failure automatically reloads the selected source. Successful edits regenerate
  the dependent mip chain in the texture's representation. If the GPU cannot
  display the complete decoded image in one texture, Spot Heal is unavailable
  instead of risking an edit at the wrong source coordinate.
- `Ctrl+Z` or `Command+Z` undoes an in-memory pixel patch, the shifted equivalent
  or `Ctrl+Y` / `Command+Y` redoes it, and Esc leaves the tool. A submitted repair finishes and applies
  after the inspector closes; navigation clears edit history and any stale worker
  result.
- Spot Heal is deliberately scoped to small repairs. It does not expose prompts,
  model settings, generative fill choices, or an automatic enhancement mode.

These controls follow the practical Heal contract documented by
[Adobe Lightroom](https://helpx.adobe.com/lightroom/desktop/using/heal-tool.html):
size, feather, and a way to refresh automatically chosen source content. The
ranking design takes the bounded, deterministic part of the nearest-neighbor
patch approach described by
[PatchMatch](https://gfx.cs.princeton.edu/pubs/Barnes_2009_PAR/index.php), while
the fallback follows the structure-propagation direction of exemplar and fast
marching inpainting rather than adding a model runtime. Full global PatchMatch,
generative fill, and an unbounded Poisson solve are outside this focused tool.

### Resize

- Enter with `Ctrl/Cmd+Shift+R`, or Edit > Resize while viewing an image outside
  Compare, Collage, or active edits. The modal accepts target width and height
  up to 16,384 pixels per edge and 64 megapixels total, supports an aspect lock
  toggle, provides 25%, 50%, 75%, and 200% scale presets, and offers `Lanczos3`,
  `Catmull-Rom`, `Triangle`, and `Nearest` resampling filters.
- Resampling runs off the UI thread through a bounded sliding-window separable
  resampler in linear IEC 61966-2-1 light (using the canonical bit-exact LUT in
  `color`), with fallible `try_reserve_exact` allocations and cooperative
  cancellation when the dialog closes. Semitransparent sources premultiply
  straight alpha cleanly in linear light around non-nearest filters without
  duplicating the source buffer.
- Applying Resize presents the resized frame in memory, clears pending
  transforms and source animation/page sequences, marks the image edited in
  memory, and never modifies the source file on disk (`Save As` persists a copy).

### Print and actual-size preview

- Enter with `Ctrl/Cmd+P` or File > Print. The modal renders an actual-size
  physical sheet preview calibrated to paper and printable-margin bounds. Paper
  presets keep `4 x 6 in` (`288 x 432 pt`) distinct from `10 x 15 cm`
  (`283.465 x 425.197 pt`), alongside `Letter`, `A4`, and validated `Custom`
  paper in inches or millimeters (`<= 14,400 pt` per edge), with Portrait and
  Landscape orientations. Changing units preserves the measurement without
  rounding it to two decimals. Custom dimensions accept a decimal comma or
  point even when reselecting Custom after a preset.
- Sizing offers `Fit`, `Fill-crop` (draggable focal offset within the slot), and
  `Exact size` (independent width/height with aspect lock, refusing dimensions
  that exceed the printable area instead of shrinking silently).
- Only the movable crop axis gets a slider. The slider and gamut readout
  follow the visible photo when leaving sheet mode. Returning to the sheet
  restores the selected slot.
- Multi-photo sheet mode arranges up to 12 tiles from the current photo or
  next folder photos (skipping deferred camera RAW files) at exact requested
  tile size with configurable gap and optional trim marks. When trim marks cause
  a layout to exceed margins while the tiles alone fit, viewr asks explicitly to
  omit trim marks instead of scaling the photos down.
- Export PDF writes a pure-Rust single-page PDF 1.4 document with exact
  `/MediaBox`, `/ViewerPreferences << /PrintScaling /None >>`, deterministic
  zero-timestamp sRGB `/ICCBased` color space, and image `/XObject` (`FlateDecode`
  RGB24 over white paper) coordinates, zero paths/timestamps/usernames/metadata,
  sequential per-tile compression, effective PPI tracking (with an under-150 PPI
  soft-detail advisory), and no-follow atomic replacement
  (`write_print_pdf_from_slots`).
- On Windows, clicking Print seeds `DEVMODEW` via `PD_RETURNDEFAULT` for the
  selected stock and orientation before opening `PrintDlgExW`, preserves printer
  and device selection (`DEVNAMES` and `DEVMODEW`) across Apply and
  reconfirmation loops unless paper stock or orientation changes in viewr, and runs
  a strict post-dialog `recheck_printer_settings`. Exact size requires the
  driver to return `DM_SCALE` with 100%. An unchanged default value without
  that flag, N-up or borderless auto-expand cannot confirm exact size.
  Viewr maps opposite corners to printer pixels using the same rounding as
  trim marks so adjacent tiles share an edge. Clipped jobs are blocked. Even a change smaller than the driver's half-point rounding tolerance
  requires a new check that every tile and trim mark fits. Windows pairs
  `SetStretchBltMode(HALFTONE)` with `SetBrushOrgEx`, prescales
  tiles exceeding 2x printer device dimensions in linear `Lanczos3`, and streams
  one GDI DIB tile at a time via `StretchDIBits`. Non-Windows hosts show an
  explicit PDF-export-ready notice with zero spooler calls until macOS and
  Linux print backends are implemented and verified.
- Session-only soft-proofing in Print preview simulates local bounded RGB, CMYK,
  or Grayscale `.icc`/`.icm` printer profiles (`<= 10 MiB`, regular-file open)
  or the built-in Grayscale (Gamma 2.2) target with Relative Colorimetric or
  Perceptual intent and an out-of-gamut highlight overlay. The preview
  composites transparency over white in linear light before proofing and
  display conversion. The gamut percentage describes the whole slot preview,
  including pixels outside the print crop. Soft-proofing affects
  only the Print preview textures; printed and PDF output remain sRGB and zero
  profile paths or settings are persisted.

![viewr displaying Print preview with physical paper dimensions, margins, and session-only soft-proofing controls](screenshots/viewr-print-example.png)

### Default image viewer

- File > Default Image Viewer opens an opt-in guide. viewr never changes file
  associations during installation or startup, and it does not store an
  association preference that could diverge from operating-system state.
- The guide starts with PNG and JPEG and makes clear that ownership is selected
  per file type. On Windows it opens the native Default Apps settings and explains
  the Open with fallback. On Linux it explains the desktop settings route and
  offers copyable `xdg-mime` commands for the installed desktop entry. On macOS
  it explains Finder's Get Info, Open with, and Change All flow, and distinguishes
  an application bundle from a portable command-line build.
- The guide is a named modal, blocks background input, and closes with its button,
  backdrop click, or Escape. Any association change still requires an explicit
  operating-system choice outside viewr.

### Help, updates, and product identity

- Help > Keyboard Shortcuts, `?`, and F1 open a centered modal with the same
  shortcut catalog as About. It blocks background input. Close, a backdrop
  click, or Escape dismisses it and returns focus to the photo.
  Crop, Spot Heal, and a text field keep `?`. Opening the list does
  not cancel a decode or a neighbor prefetch.
- Help > About viewr opens a centered modal that blocks background input and
  closes with its Close button, backdrop click, or Escape. On a short window the
  body scrolls so Close stays reachable.
- It exposes version, platform, license, the grouped shortcut catalog, and the
  local-only privacy contract. About, the empty state, and README essential
  controls quote `shortcuts` instead of a truncated one-line summary. Its modal
  container has an explicit accessible window name.
- Help > Get latest release opens a separate centered modal with the running
  version and one prominent Get latest release action. It does not check a network,
  claim that the running build is latest, download, or install. The action opens
  the official stable release in an external browser only after the user activates
  it. The CLI `viewr update` command (shipped in v0.8.0) is the user-run release
  check. This modal does not perform it. Terminal installation commands remain
  in the install guide and CLI.

### Micro-interactions
- Buttons use deterministic hover, active, selected, and focus colors. Custom
  controls paint a visible 2px amber focus ring.
- Panel state is immediate and deterministic. `T`, `G`, and `I` control full
  visibility; chevrons control compact collapse; View controls left/right position.
  Each action performs one state change, reserves the exact new viewport, and
  refits the image. No panel slides over the photo, no control hides on pointer
  movement, and no idle timer changes layout. Never animate backdrop blur or
  box-shadow.

### Anti-patterns (do not)
Crossfade on every navigation; spinners on prefetched images; a black or
background flash between images; easing on directly-dragged values; staggered or
bouncy chrome entrances; a confirmation modal for delete; any idle motion on the
photo (parallax, Ken Burns, bounce); floating tool or thumbnail panels that cover
the image; disappearing controls that are difficult to summon; unprompted AI suggestions, "smart" tooltips, or any proactive UI popups; ASCII arrows used
as disclosure icons.

### Reduced motion
Current interactions are immediate and contain no positional, spring, parallax, or
idle animation. If motion is added later, reduced-motion behavior must land with it
and be validated before the motion can ship.

## Accessibility

- Every interactive element has a visible `:focus-visible` amber ring and a
  keyboard path. Keyboard-first is the primary mode.
- Hit targets are at least 36px; icon resting color holds AA contrast on the
  background; there is no permanent low-contrast tutorial text (the mockup's
  helper line does not ship).
- Custom-painted icon buttons, disclosure buttons, and thumbnails publish
  explicit button labels and selected state to egui's accessibility tree.
- Crop publishes its exact source-pixel origin and dimensions. Windows and macOS
  connect the egui tree directly to native assistive technology through AccessKit.
  Linux connects through AccessKit/AT-SPI only after startup validates local Unix
  D-Bus addresses and installs a fail-closed kernel policy denying Internet socket
  creation and io_uring. An external Windows UI Automation test exercises the
  native provider and action path. Manual screen-reader acceptance remains
  required on all three targets; `ACCESSIBILITY.md` defines the release matrix.
- Tooltips carry the keyboard shortcut so power users learn the keys. Automated
  tests enforce at least a 4.5:1 contrast ratio for normal text, muted text,
  accent controls, and primary-button text on their actual surfaces.

## The invariants that define "exceptional"

1. Focal-point-anchored wheel zoom: the pixel under the cursor stays locked under
   the cursor.
2. Instant navigation that holds the old texture until the new one is ready, so
   there is never a black frame between images.
3. Color fidelity from the source profile to the display that owns the window,
   with explicit fallback instead of silent guessing. Input RGB profile conversion
   is implemented. Unmanaged Windows-legacy and real X11 apply the admitted
   display ICC to presented pixels and refresh it when the window changes
   monitor. Wide-gamut preservation and HDR remain later work.

Every other item here is refinement. These are what make the viewer feel correct
in a way users trust without needing to name the implementation.
