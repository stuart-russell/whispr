# 07 — Gateway EventLoop (stream, dispatch, heartbeat, reconnect)

Status: ready-for-agent ✓ completed

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Create the `EventLoop` module in `whispr-core`. It encapsulates a background async task that owns the `EchoClient`, opens the Gateway stream, and processes events in a loop. Responsibilities:

1. **Subscribe** to Channels the user is viewing (updates subscriptions on navigation).
2. **Dispatch** incoming `EchoEvent` variants to `EchoModel.update()` — `MessageCreated`, `MessageEdited`, `MessageDeleted`, `ReactionAdded`, `ReactionRemoved`, `PresenceUpdated`, `ChannelCreated`, `MemberJoined`, etc.
3. **Heartbeat** — call `echo.presence().heartbeat()` on a configurable interval (default 60s).
4. **Reconnection** — on stream drop, retry with exponential backoff. Emit `GatewayStatus::Reconnecting { attempt }` to the model so the UI can show "Reconnecting...". On Session expiry, emit `SessionExpired` — the model triggers the login flow.
5. **Startup sequence**: restore Session → open Gateway → authenticate → load cached state → subscribe current Channels → process events.

The EventLoop communicates state to the model via a channel or by holding a reference to the `Model<EchoModel>`. Write unit tests with a mock `EchoClient` that simulates events, disconnects, and session expiry.

## Acceptance criteria

- [ ] EventLoop opens Gateway stream on `EchoClient` and sends `Authenticate`
- [ ] Incoming `MessageCreated` events update `EchoModel` message lists
- [ ] Incoming `PresenceUpdated` events update `EchoModel` presence state
- [ ] Heartbeat fires on interval (testable with `tokio::time::pause()`)
- [ ] On stream drop, reconnection retries with increasing delay (1s, 2s, 4s, 8s, ... up to 60s max)
- [ ] On successful reconnection, re-subscribes to current Channels
- [ ] On `SessionExpired`, model transitions to unauthenticated state
- [ ] Unit tests: mock events dispatched correctly, heartbeat timing, reconnection backoff

## Blocked by

- #02 (EchoModel — needs model to update)
