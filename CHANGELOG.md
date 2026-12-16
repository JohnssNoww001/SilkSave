# Changelog

## 1.1.1 — 2026-12-08

Desktop fixes and a UI pass on the two areas you circled.

### Fixed — "Shred original" silently did nothing

Vaulting a file with **Shred original** enabled could leave the original sitting in the Downloads
folder with no explanation. The cause: Windows refuses the delete with error 32
(`ERROR_SHARING_VIOLATION`) while the file is held open — a media player you just used to check the
download, an antivirus scan, or the shell indexer — and the old code discarded that error with
`let _ =`.

- The shred is now **retried three times, 700 ms apart**, which clears the usual transient locks.
- Vault add returns `{ entry, shredded, shred_note }`. The UI now says *"original shredded"*, or the
  exact reason the file was kept ("still open in another program … close it and delete manually").
- The transfers row is removed only when the file is genuinely gone.
- Auto-vault during a download reports the same way (and logs to `silksave.log`).
- Verified against a file held open by another handle: entry created, `shredded: false`, note
  naming error 32. With the handle released: `shredded: true`, original gone.

The locked-vault message is clearer too: *"Vault is locked — unlock it first (it auto-locks after a
period of inactivity)"*.

### Changed — folder icon and download options

- **Animated folder** replaces the 📂 emoji, ported from the supplied Uiverse component
  (Uiverse.io by Cobp) to vanilla CSS — no Tailwind build step. Amber folder with paper layers that
  fan open on hover (`rotateX`), at 26 px so it fits the action buttons. Used in the transfers row
  actions and beside *Save to Vault*.
- **Download Options** are now pill toggles that highlight when checked, replacing bare checkboxes.

### Notes

- Desktop version bumped to 1.1.1 so the fixed build is distinguishable from the earlier 1.1.0.
- The Android tree was reworked independently between releases; this changelog covers desktop only.

---

## Earlier (1.1.0 and before)

Security hardening (vault master key no longer a compile-time constant, per-chunk AEAD binding,
path-traversal fix in backup import, CSP), download-engine correctness (Range/`206` validation,
truncation detection, no more instant-complete), startup resilience, and wiring the backend features
into the desktop UI (pause/resume/retry, vault backup/restore/PIN change, scheduler, diagnostics).
