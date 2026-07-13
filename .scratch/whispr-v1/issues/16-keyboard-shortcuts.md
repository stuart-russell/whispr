# 16 — Keyboard shortcuts

Status: ready-for-human ✓ scaffolding-complete

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Implement the hardcoded Keyboard Shortcut set across the Whispr window. Use gpui's keybinding system (or gpui-component's `actions`):

| Shortcut | Action |
|----------|--------|
| `Enter` | Send Message (when composer focused) |
| `Shift+Enter` | Insert newline in composer |
| `Up` | Edit last sent Message (when composer empty + focused) |
| `Escape` | Clear focus / mark Channel read / cancel edit mode |
| `Ctrl+K` / `Cmd+K` | Open quick-switcher (search and jump to any Channel or DM) |
| `Ctrl+Shift+[` | Previous Guild |
| `Ctrl+Shift+]` | Next Guild |
| `Ctrl+Tab` | Next Channel in active Guild |
| `Ctrl+Shift+Tab` | Previous Channel in active Guild |

Modifier key is `Ctrl` on Linux/Windows, `Cmd` on macOS. The quick-switcher (#16a) is a small popover with a text input — typing filters Channels and DMs by name, Enter navigates to the selected match, Escape dismisses.

## Acceptance criteria

- [ ] Enter sends Message when composer is focused
- [ ] Shift+Enter inserts newline in composer
- [ ] Up edits last Message when composer is empty
- [ ] Escape dismisses edit mode, popovers, and quick-switcher
- [ ] Ctrl+K / Cmd+K opens quick-switcher popover
- [ ] Quick-switcher filters Channels/DMs by typed name
- [ ] Ctrl+Shift+[/] cycles Guilds forward/backward
- [ ] Ctrl+Tab / Ctrl+Shift+Tab cycles Channels within a Guild
- [ ] Cmd modifier used on macOS, Ctrl on Linux/Windows

## Blocked by

- #05 (MainLayout — shortcuts operate within the panel layout)
- #08 (Guild/Channel nav — quick-switcher needs Channel/DM data)
- #19 (Reactive pipeline — guild/channel cycling updates active state reactively)
