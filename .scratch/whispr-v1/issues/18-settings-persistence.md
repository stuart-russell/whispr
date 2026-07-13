# 18 — Settings persistence + loading/error states

Status: ready-for-human ✓ scaffolding-complete

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Wire up settings persistence via `MessageCache` and add graceful loading/error states throughout the app:

**Settings persistence**: Panel sizes (from #05 resizable dock), theme preference (`"dark"` or `"light"` from #15), and last-selected Guild/Channel are stored in the SQLite cache via `set_preference()` and restored on startup. The user's window position and size are also persisted to preferences on close and restored on next launch.

**Loading states**: When the client is connecting to the Echo Server (startup, reconnection), show a status indicator:
- "Connecting..." — initial connection attempt
- "Reconnecting..." — stream dropped, retrying
- "Session expired — please login" — token invalid

The status bar (a thin strip at the bottom of the window, or an inline banner) shows the current connection status. Use gpui-component `status_bar`.

**Error states**: Gracefully handle:
- Server unreachable on login → error message on LoginSheet
- Message send failure → show error toast and leave content in composer (don't clear on failure)
- Gateway stream error → show reconnecting status, don't crash

**Startup sequence orchestration**: Wire `App` startup to call `SessionStore::restore()` → if token valid, spawn `EventLoop` → load cache into model → open window with main layout. If no token, open window with login sheet shown.

## Acceptance criteria

- [ ] Panel sizes persist across app restarts
- [ ] Theme preference persists across app restarts
- [ ] Last-selected Guild and Channel restored on launch
- [ ] Window position/size restored on launch
- [ ] Status indicator shows "Connecting..." during initial Gateway connection
- [ ] Status indicator shows "Reconnecting..." with attempt count during retries
- [ ] "Session expired" triggers login sheet
- [ ] Server unreachable shows error on LoginSheet (not a crash)
- [ ] Message send failure shows toast/error and preserves composer content
- [ ] Full startup sequence works: token restore → cache hydrate → Gateway connect → UI ready

## Blocked by

- #06 (MessageCache — settings persistence uses the cache)
- #19 (Reactive pipeline — settings loaded into AppModel on startup, views react to changes)
