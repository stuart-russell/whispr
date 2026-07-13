# 15 — Theme system (dark/light, OS-following, toggle)

Status: ready-for-human ✓ implemented

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Define dark and light theme palettes using gpui-component's `Theme` and `ThemeColor` infrastructure. On startup, detect the OS preference (dark/light mode) and apply the matching theme. Expose a theme toggle in a settings panel (simple sheet or popover) so the user can override.

The theme system should be structured for extensibility: theme definitions are data, not scattered conditionals. Each theme is a struct or config mapping semantic color keys (e.g., `surface`, `text_primary`, `accent`) to color values. gpui-component widgets pick up theme colors automatically once the theme is set globally.

Apply the theme to all existing views — verify that GuildSidebar, ChannelList, MessagePanel, MemberList, LoginSheet, and all MessageBubble elements respect the active theme.

## Acceptance criteria

- [x] Dark theme renders correctly across all existing views
- [x] Light theme renders correctly across all existing views
- [x] OS preference detected on startup, correct theme applied
- [x] Theme toggle switches between dark and light
- [x] Theme preference persisted via `MessageCache` (survives restart)
- [x] Theme definitions are data-driven (permit adding more themes in v2)
- [x] gpui-component widgets (buttons, lists, inputs) pick up theme colors

## Blocked by

- #01 (window scaffold — theme applies to the window and all views)
- #19 (Reactive pipeline — theme toggle updates model state reactively)
