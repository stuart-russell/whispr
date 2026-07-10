# 03 — Session persistence (keychain)

Status: ready-for-agent ✓ completed

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Create the `SessionStore` module in `whispr-core`. It reads and writes the Echo Session Token to the platform keychain: macOS Keychain, Linux secret-service (via dbus), Windows Credential Manager. Expose three methods: `store(session: Session)`, `restore() -> Option<Session>`, `clear()`. The token is stored as a JSON blob containing `session_id`, `identity_id`, and `token`. On `restore()`, return `None` if no token exists or if the stored data is unparseable. Use the `keyring` crate as the cross-platform abstraction or per-platform conditional implementations. Write unit tests with mocked keychain backends.

## Acceptance criteria

- [ ] `SessionStore::store()` writes Session JSON to the platform keychain
- [ ] `SessionStore::restore()` returns `Some(Session)` for a previously-stored token
- [ ] `SessionStore::restore()` returns `None` when no token exists
- [ ] `SessionStore::clear()` removes the stored entry
- [ ] Unit tests cover store → restore → clear round-trip with mock backends

## Blocked by

- #02 (EchoModel — needs the Session type definition)

Can start before #02 if Session type is agreed-upon struct shape.
