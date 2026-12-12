# Gallery responsive shell: sidebar + pane, round-robin card columns, the terminal idiom, and device-input adaptation

**Learned:** 2026-12-12 · **Updated:** —
**Applies to:** NSH 0.6.0 (`examples/gallery-rs`)
**Confidence:** verified
**Sources:** `nsh/examples/gallery-rs/native/src/ui/layout.rs`, `.../ui/page.rs`, `.../shell.rs`, `.../ui/device.rs`, `.../demos/mod.rs` (index), `.../lib.rs`, `theme.json`

One app, three presentations, decided by *window width and platform
idiom*, with the layout re-made (not re-styled) when it crosses a
threshold.

## 1. The layout decision

`desktop()` (ui/layout.rs L30–32): the sidebar+pane layout is taken when
`window().width ≥ 700 pt` on desktop OSes, `≥ 900 pt` elsewhere (iPad
landscape, Catalyst); **phones never take it**. It reads `window()`, so
any reactive use of it tracks the window size; the root component switches
shells via `when(desktop, shell::desktop_layout).otherwise(shell::phone)`
(lib.rs L36) — the shell is **made again** on crossing, so demos can read
`desktop()` once at build time instead of tracking (page.rs L137 uses
`untracked(desktop)`).

State carries over between layouts both ways: phone→desktop seeds
`Selected` from the pushed demo and pops the stack (shell.rs L146–154);
desktop→phone re-pushes the selected demo (L130–141). "The demo open when
it last ran" persists under a `Storage` key and restores on boot — with a
guard that the first frame may arrive before the window has a real size
(0×0), so restoration waits for one (shell.rs L96–109).

## 2. Sidebar + pane anatomy (shell.rs)

- Sidebar: fixed **264 pt** (`SIDEBAR`), `INSET` background, 1px right
  hairline (`border_r_1` + `LINE`); header block (32pt rounded logo +
  title + "NSH · <OS>" caption), grouped rows under uppercase 11pt
  letterspaced group titles, a footer with the live window size + layout
  hint. Terminal sidebar: 20 cells (160 pt), no logo/icons/hint.
- Rows: 36pt, rounded CONTROL; hover fill / selected fill via
  `AdaptiveColor::new()` one-offs (L219–220 — the pairs mix *opposite*
  roles across appearance: `BORDER.light` vs `RAISED.dark` selected,
  `SURFACE.light` vs `LINE.dark` hover); the selected row also shows the
  accent bar and swaps icon tint; accessibility `role(Button)` +
  `selected` state on every row.
- Pane: toolbar (breadcrumb "Group › Demo" in terminal; name + hint in
  GUI) over `view().flex_1().child(dynamic(move || … untracked(demo().content)))`
  (L450–453) — selecting another demo rebuilds only the pane.
- What a demo *pushes* (sub-screens) opens over the pane in the same
  `nav_stack` in both layouts; the pushed screens element is shared
  (`pushed()`, L54–67), keyed per route, `on_dismiss` → truncate for
  native back gestures.

## 3. Card columns (ui/page.rs)

`DemoPage` (L26–208) is the reusable content layout:

- Phones: one column, `p_4()` page padding, `gap_4`, `.bottom(40)` tail
  space; cards fade in (`appear()` per card).
- Desktop: column count = `columns_for(380.0, most_columns, pane_width(),
  20.0)` — `floor((width − 48 + gap) / (min + gap)).clamp(1, max)`
  (layout.rs L58–60, unit-tested). Cards are stored as `MakeCard =
  Rc<dyn Fn() -> AnyElement>` closures, **dealt round-robin `i % n` into
  the columns**; when the count changes, the `dynamic` re-deals and every
  card is *made again* — so card state must live in the demo's signals,
  not the builder (MakeCard doc L14–17).
- Column page `max_w(n*560 + 48)` and `self_center` on non-terminal.
- Content after the cards (`.child(..)`) rides *inside* the scroll view —
  a demo's modals/sheets are siblings of the cards.

## 4. The terminal idiom

`terminal()` = `idiom() == Idiom::Terminal` (layout.rs L38–40). NSH treats
a terminal as a first-class platform with its own units: `TERMINAL_ROW`
16pt / `TERMINAL_COLUMN` 8pt (one Cell of the default 8×16). The adaptation
pattern is **a branch at the top of each component's `into_element`**, not
scattered conditionals: Card renders `border_1` + cell-padded padding
instead of rounded shadowed surface and its head as a plain text row
(parts.rs `card_surface`/`terminal_head`); Button becomes one row high,
brackets via padding, no glyphs; Toggle delegates to `nsh/base`'s switch
(controls.rs L40–45); IconTile/Badges render empty (or nothing); spacing
snaps via `whole_rows`/cell constants; sidebar shows selection as
semibold + colors instead of fills. The palette carries over unchanged.

## 5. Platform & input adaptation

- Headers: iOS/Android get the **system's** nav bar; desktop/web draw
  `PageHeader` (`draws_header()`, parts.rs L71–73). `titled(title)` picks
  the right screen for you; `header_style_with` tints the system bar with
  the app's colors.
- Wording: `hint("tap…", "click…")` swaps touch/pointer phrasing by
  `is_desktop()` (device.rs L8–10).
- Desktop affordances: `bind_refresh()` (device.rs L18–24) binds Cmd/Ctrl+R
  as the desktop stand-in for pull-to-refresh, returning the key label for
  the hint; browsers/dev hosts that keep the reload key are excluded.
- Sheets pad with `safe_area().bottom` and adopt `theme().radius` so
  bottom sheets meet the home indicator (`ui/sheet.rs` L109–112).

## Applying to Galvanized

Galvanized's documents/contacts tabs want exactly this shell: threshold
switch on `window().width` with `when(desktop, …)/otherwise(…)`, a fixed-
width inset sidebar with hairline, hover+selected row states (accent bar
candy), static registry of screens keyed by address, `DemoPage`-style
columns for the documents grid, and a `Storage`-keyed restore of what was
open. Keep `Idiom::Terminal` branches in mind only if we ship terminal
targets.
