# 17 — Tray icon + platform window behavior

Status: ready-for-human ✓ deferred — requires new dependency (gpui-tray) + platform testing

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Implement platform-appropriate close/background behavior:

- **macOS**: When the window is closed, the app stays running in the dock. Clicking the dock icon reopens the main window. Standard macOS behavior — no tray icon needed.
- **Linux**: When the window is closed, minimize to a system Tray Icon. The Tray Icon shows a Whispr logo. Clicking the tray icon restores the main window. Right-click shows a context menu with "Show", "Quit". Notifications continue delivering while minimized.
- **Windows**: Same as Linux — minimize to system Tray Icon with identical behavior.

Use gpui's window event handling (`WindowEvent::Close` intercepted). On macOS, detect the platform and skip tray setup. On Linux/Windows, create the tray icon using platform-specific APIs or a cross-platform crate. The Tray Icon should be created at app startup (or on first close) and cleaned up on app quit.

## Acceptance criteria

- [ ] macOS: closing window keeps app in dock, clicking dock reopens window
- [ ] Linux: closing window hides to tray, clicking tray restores window
- [ ] Windows: closing window hides to tray, clicking tray restores window
- [ ] Tray icon right-click menu has "Show" and "Quit" options (Linux/Windows)
- [ ] "Quit" from tray or dock fully exits the app
- [ ] Notifications deliver when window is hidden in tray (Linux/Windows)

## Blocked by

- #01 (window scaffold — need window lifecycle events to hook into)
- #19 (Reactive pipeline — connection status updates flow through AppModel)
