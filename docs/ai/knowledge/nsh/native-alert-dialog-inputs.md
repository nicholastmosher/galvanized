# NSH 0.8.1 native alert dialogs: at most one text field, and several hosts render none

**Learned:** 2026-12-13 · **Updated:** —
**Applies to:** nsh-base **0.8.1** (`src/alert_dialog.rs`)
**Confidence:** verified
**Sources:** nsh-base 0.8.1 `src/alert_dialog.rs` (read in the cargo registry cache: `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/nsh-base-0.8.1/src/alert_dialog.rs`)

`alert_dialog()` is a **native** alert — what it can host depends on the
platform's alert implementation, which bounds what app dialogs can ask of
the user:

- **At most one text field.** `AlertDialogOptions` carries
  `input: Option<AlertDialogInput>` (one field) and `AlertDialogResult`
  reports that field as a single `value: Option<SharedString>`. There is
  no multi-input form support and no return of several values.
- **Several hosts have no text field at all.** Per the crate's own doc
  comment (`alert_dialog.rs`, the `input` field's docs): *"Where the
  platform's alert has no text field (Windows, Linux, the terminal,
  GPUI), the alert shows without one and `value` is `null`."* A dialog
  that needs typed input (for example "paste a ticket to add a
  contact") **cannot** be built on the native alert for those hosts —
  the app shows an unfillable alert. Design app-UI surfaces (an inline
  panel, a Sheet, …) instead; the galvanized-nsh address book did
  exactly that after this finding (2026-12-13).
- **Input is an alert-form feature only:** `show` rejects `input` with
  `presentation: ActionSheet` up front.
- Still useful on supporting hosts: `required` disables every non-cancel
  action while empty and makes return choose none; `select_text_on_focus`
  makes typing replace the default; the field is focused when shown.

**Receipts:** the source file above (options struct, result struct, the
host limitation doc comment, and the `ActionSheet` rejection check in
`show`).
