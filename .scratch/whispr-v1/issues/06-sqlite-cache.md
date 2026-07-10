# 06 — SQLite MessageCache + startup hydration

Status: ready-for-agent ✓ completed

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Create the `MessageCache` module in `whispr-core`. It manages a local SQLite database storing: Messages (per-Channel), Guild metadata, Channel trees, Persona lists (per-Guild), and user preferences (theme, panel sizes, last-selected Guild/Channel). Expose methods: `load_guilds()`, `load_channels(guild_id)`, `load_messages(channel_id, cursor, page_size)`, `insert_message(message)`, `get_preference(key)`, `set_preference(key, value)`. On startup, `EchoModel` calls into the cache to hydrate its state instantly — the UI shows cached data while the Gateway stream connects in the background. The cache is updated whenever fresh data arrives from the server. Write unit tests for read/write round-trips and pagination.

## Acceptance criteria

- [ ] SQLite database is created on first run (schema via migration or `CREATE TABLE IF NOT EXISTS`)
- [ ] `load_guilds()` returns previously-stored Guild list
- [ ] `load_messages()` returns Messages in chronological order with cursor-based pagination
- [ ] `insert_message()` deduplicates by message_id (no duplicates on re-cache)
- [ ] Preferences round-trip: `set_preference("theme", "dark")` → `get_preference("theme")` returns `"dark"`
- [ ] Startup hydration: `EchoModel` populates from cache before Gateway connects
- [ ] Unit tests cover all read/write paths

## Blocked by

- #02 (EchoModel — cache integrates with the model's state)
