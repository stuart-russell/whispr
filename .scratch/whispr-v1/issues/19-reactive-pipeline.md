# 19 — Reactive pipeline (CoreModel + AppModel + EventLoop wiring)

Status: ready-for-agent ✓ completed

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Establish the reactive state architecture per [ADR-0001](../../docs/adr/0001-reactive-state-architecture.md). This is the foundational prerequisite for issues 09–18.

### Phase 1: CoreModel cleanup

Refactor `whispr-core/src/model.rs`:

- **Remove `apply_event()`** — event application moves to AppModel
- **Remove `RwLock<T>` fields** — replace with plain `Vec`/`HashMap` fields (CoreModel is single-threaded, owned by AppModel on the gpui thread)
- **Remove `set_active_guild()` / `set_active_channel()`** — these are view state, not model state; belongs in AppModel
- **Clean interface**: getters (`guilds()`, `channels_for()`, `messages_for()`, `personas_for()`, `presence_of()`), setters for mutations (`load_guilds()`, `send_message()`, `edit_message()`, `hydrate_from_cache()`), auth (`login()`, `register()`, `restore_session()`, `connect()`)
- **Add `apply_event(event: &EchoEvent)`** back but as a pure state mutation (no RwLock, no cache write — just updates in-memory fields). Cache writes happen in a separate step called by AppModel.
- Update existing tests in `model.rs` to work without RwLock

### Phase 2: AppModel in whispr

Create `whispr/src/app_model.rs`:

- **Struct fields**: `core: CoreModel`, `cache: Option<MessageCache>`, `active_guild_id: Option<String>`, `active_channel_id: Option<String>`, projection fields (`guilds: Vec<Guild>`, `channels: HashMap<String, Vec<Channel>>`, `messages: HashMap<String, Vec<Message>>`, `personas: HashMap<String, Vec<Persona>>`, `presence: HashMap<String, i32>`)
- **`ModelEvent` enum**: `GuildsUpdated`, `MessagesUpdated { channel_id: String }`, `PersonasUpdated { guild_id: String }`, `PresenceUpdated { identity_id: String }`, `ActiveGuildChanged`, `ActiveChannelChanged`, `SessionRestored`, `ConnectionStatusChanged`
- **`update(event: &EchoEvent, cx: &mut Context<Self>)`**: applies event to CoreModel, syncs projection, emits typed ModelEvent
- **`mutate(f: impl FnOnce(&mut CoreModel))`**: applies a mutation to CoreModel, syncs affected projection fields
- **Projection sync helpers**: `sync_guilds()`, `sync_messages(channel_id)`, `sync_presence()`, etc.
- **View-state methods**: `set_active_guild()`, `set_active_channel()`, `active_guild_id()`, `active_channel_id()` — these live here, not in CoreModel

### Phase 3: GuiEventHandler adapter

Create `whispr/src/event_handler.rs`:

- Implements `whispr_core::event_loop::EventHandler`
- Holds a `WeakEntity<AppModel>`
- `on_event()`: calls `self.model.update_model(cx, |model, cx| model.update(&event, cx))`
- `on_gateway_status()`: updates connection status in AppModel, emits `ConnectionStatusChanged`
- `on_heartbeat()`: no-op for now (heartbeat sends via SDK, not model)

### Phase 4: Wire EventLoop at startup

Modify `whispr/src/app.rs`:

- After successful login or session restore, spawn the EventLoop as a gpui async task
- Create `GuiEventHandler` with weak ref to AppModel
- Call `event_loop.start()` inside the spawn
- The EventLoop's Gateway stream begins delivering events → GuiEventHandler → AppModel → views re-render

### Phase 5: Migrate views to AppModel

Refactor `whispr/src/app.rs` views to read from AppModel's Projection instead of direct RwLock getters:

- `render_guild_sidebar()`: reads `app_model.guilds()` from Projection
- `render_channel_list()`: reads `app_model.channels_for(guild_id)` from Projection
- `render_message_list()`: reads `app_model.messages_for(channel_id)` from Projection
- `render_member_list()`: reads `app_model.personas_for(guild_id)` + `app_model.presence_of()` from Projection
- Login/auth flow: calls `app_model.core.login()` / `app_model.core.register()`

### Phase 6: Remove cx.notify() calls

Replace all 15 `cx.notify()` calls with typed `cx.emit(ModelEvent::...)` inside `AppModel::update()`. The only remaining `cx.notify()` calls are for purely local UI state (toggling quick switcher, etc.).

## Acceptance criteria

- [x] CoreModel has no RwLock fields, no `apply_event()`, no active guild/channel state
- [x] CoreModel compiles and all existing tests pass
- [x] AppModel implements gpui `Entity`, owns CoreModel + Projection
- [x] `ModelEvent` enum covers all state change types
- [x] `AppModel::update()` applies event → syncs projection → emits typed event
- [x] `GuiEventHandler` implements `EventHandler` trait, bridges async→gpui
- [x] EventLoop spawns at startup after login, events flow to AppModel
- [x] All views read from AppModel Projection, not CoreModel directly
- [x] No `cx.notify()` calls for model-driven state (only local UI toggles)
- [x] Gateway events (MessageCreated, PresenceUpdated) trigger reactive re-renders
- [x] All existing tests pass; new tests for AppModel update/emit logic

## Blocked by

- #02 (EchoModel — refactoring the existing model)
- #07 (EventLoop — wiring the existing EventLoop implementation)
