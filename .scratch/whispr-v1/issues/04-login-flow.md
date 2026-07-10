# 04 — Login flow (sheet + auto-restore)

Status: ready-for-human ✓ completed

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Create the `LoginSheet` view: username/password fields, optional TOTP code input, Login and Register buttons, displayed as a gpui-component `sheet` on top of the main window. On startup, `EchoModel` calls `SessionStore::restore()`. If a valid token is found, the sheet is skipped and the model connects automatically. If no token or the token fails validation, the sheet appears. On successful login/register, the sheet dismisses, the Session is persisted via `SessionStore::store()`, and the main layout becomes visible.

## Acceptance criteria

- [ ] Login sheet renders over the main window content
- [ ] Username, password, and optional TOTP fields are functional
- [ ] Register form toggles from login (adds display name field)
- [ ] On first launch with no stored token, sheet appears automatically
- [ ] On subsequent launches with valid stored token, sheet is skipped
- [ ] On launch with invalid/expired token, sheet appears again
- [ ] Successful login dismisses sheet and persists token to keychain
- [ ] Error states: invalid credentials, server unreachable, registration conflict

## Blocked by

- #01 (window scaffold — need a window to render the sheet in)
- #02 (EchoModel — need model to call login/register)
- #03 (SessionStore — need persistence for auto-restore)
