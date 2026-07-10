# 01 — Window + gpui-component scaffold

Status: ready-for-human ✓ completed

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Set up the minimal Whispr window: open a gpui window via `gpui_platform::application()`, initialize `gpui_component::init()`, and render a placeholder view wrapped in a `Root`. The window has a title ("Whispr") and default bounds. The app compiles and runs on at least one Platform, proving the gpui + gpui-component dependency chain works end-to-end.

## Acceptance criteria

- [ ] `cargo build` succeeds for `whispr` crate
- [ ] Running the binary opens a native window with title "Whispr"
- [ ] Window displays placeholder text centered in the window
- [ ] Compiles on at least one of macOS / Linux / Windows

## Blocked by

None — can start immediately.
