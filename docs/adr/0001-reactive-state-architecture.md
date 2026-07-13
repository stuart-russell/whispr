# ADR-0001: Reactive State Architecture

**Status:** Accepted
**Date:** 2026-07-10
**Deciders:** Stuart, architecture review

## Context

Whispr's GUI (`app.rs`) is a 1035-line God Module with 15+ fields, zero tests, and 15 scattered `cx.notify()` calls. The `EchoModel` in `whispr-core` holds all state in `RwLock<T>` but gpui expects observable `Model<T>` for reactive re-renders. The `EventLoop` and `EventHandler` trait are fully built and tested in `whispr-core` but nothing in the GUI implements the trait — gateway events are silently dropped. Real-time features (presence, reactions, live messages) cannot work without a reactive pipeline.

## Decision

### 1. Crate split: CoreModel + AppModel

**CoreModel** lives in `whispr-core` (pure Rust, no gpui dependency). Owns the SDK client, SQLite cache, session store. Provides getters, setters, auth, cache hydration. Fully testable with standard `#[test]`.

**AppModel** lives in the `whispr` crate (gpui-aware). Wraps `CoreModel` in a gpui `Model<T>`, owns the reactive layer. Views only interact with `AppModel`.

### 2. Projection pattern

`AppModel` caches a lightweight mirror of `CoreModel`'s state — `guilds: Vec<Guild>`, `messages: HashMap<String, Vec<Message>>`, `presence: HashMap<String, i32>`, etc. Views read from this mirror (fast, no locks, gpui-observable). `CoreModel` remains the source of truth for writes.

### 3. Typed emit events

Define a `ModelEvent` enum (`GuildsUpdated`, `MessagesUpdated { channel_id }`, `PresenceUpdated { identity_id }`, etc.). `AppModel::update()` emits the specific variant after each change. Views subscribe to the variants they care about, avoiding unnecessary re-renders.

### 4. Async → gpui bridge

The `EventLoop` runs async via tokio. `GuiEventHandler` holds a weak reference to `AppModel`. Events arrive via `cx.spawn()` + `cx.update_model()`, which acquires `&mut AppModel` on the gpui thread. All state mutation and emission happens inside this atomic call.

### 5. apply_event() moves to AppModel

`CoreModel` drops `apply_event()` entirely. It becomes a pure data + SDK wrapper. `AppModel::update(event, cx)` handles: (1) apply to CoreModel, (2) sync projection, (3) emit typed event.

### 6. cx.notify() elimination

All 15 existing `cx.notify()` calls in `app.rs` are replaced by typed emits from `AppModel::update()`. Only purely local UI state (toggling quick switcher, etc.) retains `cx.notify()`.

## Consequences

- **Positive:** Every view becomes testable through `AppModel`'s interface. Gateway events flow to views reactively. The `EventLoop` — already built and tested — finally connects to the GUI. 10 blocked issues (09–18) become unblocked.
- **Positive:** `whispr-core` remains GUI-free, preserving the PRD's crate separation.
- **Negative:** Introduces a two-layer model (`CoreModel` + `AppModel`). The projection must be kept in sync — a bug in sync logic means stale views.
- **Negative:** `ModelEvent` enum grows as new features are added. This is acceptable — each variant is small and well-scoped.

## Alternatives considered

- **RwLock with manual cx.notify()** (status quo): Rejected — 15 scattered notify calls, no event routing, no testability.
- **Single gpui Model in whispr crate**: Rejected — breaks the PRD's crate separation; `whispr-core` becomes untestable without gpui.
- **Channel-based async→gpui bridge**: Rejected — `cx.spawn()` + `cx.update_model()` already solves this; a manual channel adds unnecessary complexity.
