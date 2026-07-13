# Whispr

A native desktop chat client for the Echo communications platform. Renders via gpui with a Discord-style layout (guild sidebar → channel list → message area → member list). Consumes the Echo Rust SDK for all protocol interaction.

## Language

**Echo Server**: The running Echo instance Whispr connects to. Deployed separately; not part of Whispr.
_Avoid_: Server, backend

**Echo SDK**: The `echo-sdk` Rust crate — handles gRPC connection lifecycle, auth, event streaming, heartbeat management, and idiomatic access to all Echo services (Identity, Messaging, Presence, Stream, Storage, Search). Whispr never speaks raw gRPC.
_Avoid_: Client library, gRPC wrapper

**CoreModel**: The pure-Rust state layer in `whispr-core` (no GUI dependencies). Wraps the Echo SDK client, owns the SQLite cache and session store. Provides getters, setters, auth methods, and cache hydration. The single source of truth for all Echo-derived state. Fully testable without a window.
_Avoid_: Echo Model (use CoreModel for the pure layer, AppModel for the gpui layer)

**AppModel**: The gpui-aware reactive wrapper in the `whispr` crate. Wraps `CoreModel` in a gpui `Model<T>`, owns the Projection (cached state mirror), and handles event→state→emit pipeline. Views only interact with `AppModel`. Emits typed `ModelEvent` variants to trigger targeted re-renders.
_Avoid_: View model, state store

**Projection**: A lightweight mirror of `CoreModel`'s state cached inside `AppModel` — guilds, channels, messages, personas, presence as plain fields. Views read from the Projection (fast, no locks). `CoreModel` remains authoritative for writes. Kept in sync by `AppModel::update()`.
_Avoid_: Cache, local state (use Projection for the reactive mirror)

**ModelEvent**: A typed enum emitted by `AppModel` when state changes. Variants include `GuildsUpdated`, `MessagesUpdated { channel_id }`, `PresenceUpdated { identity_id }`, etc. Views subscribe to specific variants to avoid unnecessary re-renders.
_Avoid_: State change notification, update event

**Platform**: A target OS Whispr compiles and runs on natively — macOS (Metal), Linux (Vulkan), or Windows (DX12). All three are first-class; no platform is deferred.
_Avoid_: Operating system, OS

**Login Flow**: The UI path from cold start to authenticated session. On first launch, shows a login/register sheet over the main window. On subsequent launches, restores the session token from the platform keychain and skips the sheet unless the token is expired or invalid.
_Avoid_: Auth screen, login screen, sign-in

**Session Token**: A bearer string returned by Echo's `IdentityService.Login` RPC. Stored in the platform keychain (macOS Keychain, Linux secret-service, Windows Credential Manager) — never in plaintext config files. Validated on startup; if invalid or expired, the Login Flow triggers.
_Avoid_: Auth token, JWT, API key

**SQLite Cache**: A local database for offline resilience and fast startup. Stores message history, channel/guild metadata, persona lists, and user preferences. Populated from the Echo Server on first load; serves as the display source when the Gateway stream is reconnecting. The Session Token is NOT stored here.
_Avoid_: Local DB, offline store, cache file

## v1 Scope

Whispr v1 is a text-focused Echo client: login, guild/channel navigation, message send/receive with markdown rendering, presence badges, DM conversations, and reactions. Deferred to v2: streams (voice/video/screen share), search, role/permission management, file upload (attachments).

## Theme

Whispr ships with dark and light themes, following the OS preference by default with a manual override in settings. The theme system is designed to be extensible — additional custom themes (including window transparency) can be added in the future. Built on gpui-component's `Theme` and `ThemeColor` infrastructure.
_Avoid_: Color scheme, skin, appearance mode

## Notification

A platform-native OS notification fired when the Whispr window is unfocused or minimized. Triggered by @mentions (directed at the local Identity) and incoming DM messages. Implemented via `notify-rust` across all three Platforms.
_Avoid_: Push notification, alert, ping

## Keyboard Shortcut

A globally-available keybinding for common actions: `Enter` sends, `Shift+Enter` inserts newline, `Up` edits last message, `Escape` marks channel read, `Ctrl+K` / `Cmd+K` opens quick-switcher. Hardcoded defaults in v1; rebindable in v2.
_Avoid_: Hotkey, keybind (use for configurable bindings in v2)

## Tray Icon

A system-tray presence for Whispr on Linux and Windows; on macOS, the app persists in the dock after the last window closes. Allows Notifications to deliver even when no window is visible. Platform-appropriate behavior per OS convention.
_Avoid_: Menu bar icon, system tray applet

