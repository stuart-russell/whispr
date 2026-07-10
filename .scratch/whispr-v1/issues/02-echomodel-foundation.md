# 02 — EchoModel foundation

Status: ready-for-agent ✓ completed

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Create the `EchoModel` struct in `whispr-core`. It wraps the `echo-sdk` `EchoClient` and exposes the core state needed by all views: current Session, Guild list, Channel list (per-Guild), and ability to login/register. Views will read from this model; the EventLoop (issue #7) will write to it. Use a gpui `Model` so views can observe changes. Write unit tests with a mock `Transport` to verify state transitions without a running Echo Server.

## Acceptance criteria

- [ ] `EchoModel` wraps `EchoClient` and exposes getters for Session, Guilds, Channels
- [ ] `login()` and `register()` methods call through to the SDK and update model state
- [ ] Model is accessible as a gpui `Model<EchoModel>` for reactive observation
- [ ] Unit tests cover login/register state transitions with mock SDK transport
- [ ] No GUI dependencies — compiles without gpui in scope

## Blocked by

None — can start immediately.
