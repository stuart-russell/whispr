# Whispr v1 — Native Echo Desktop Client

Status: ready-for-agent

## Problem Statement

Echo is a self-host-first communications platform with a stable, versioned gRPC Protocol. All interaction today happens through a REPL-based CLI client (`echo-client`). There is no desktop client. Users cannot browse Guilds, read Messages in a scrollable history, see who is online via Presence, send Reactions, or receive desktop Notifications — all core chat behaviors. Without a desktop client, Echo cannot be adopted by non-developer communities.

## Solution

Whispr is a native GPU-accelerated desktop chat client for Echo, built in Rust on gpui-component. It provides a Discord-style layout — Guild sidebar, Channel list, Message area with markdown rendering, and Member list with Presence indicators. Users login once; the Session Token is persisted in the platform keychain for seamless relaunch. Real-time events stream through the Echo SDK's Gateway connection. Messages are cached in SQLite for instant startup. The client targets macOS, Linux, and Windows as first-class Platforms with platform-appropriate Tray Icon behavior and native desktop Notifications for @mentions and DMs.

## User Stories

### Authentication
1. As a new user, I want to register an Account from the client, so that I can create an Identity and start using Echo without touching a CLI.
2. As a returning user, I want the client to restore my Session automatically on launch, so that I don't have to login every time.
3. As a user with an expired Session, I want to be shown the login form again, so that I can re-authenticate cleanly.
4. As a user with MFA enabled, I want to enter my TOTP code during login, so that my Account remains secure.
5. As a user with multiple Accounts, I want to logout and switch Accounts, so that I can separate personal and community Identities.

### Navigation
6. As a user, I want to see all my Guilds as icons in a sidebar, so that I can quickly switch between communities.
7. As a user, I want to see an unread indicator on Guild icons, so that I know which communities have new activity.
8. As a user, I want to see all Channels in the selected Guild as a tree, so that I can browse text channels and categories.
9. As a user, I want to see my DM conversations listed separately, so that I can easily access private conversations.
10. As a user, I want to open a Keyboard Shortcut quick-switcher (`Ctrl+K` / `Cmd+K`), so that I can jump to any Channel or DM by typing its name.
11. As a user, I want to cycle through Guilds with `Ctrl+Shift+[` / `]`, so that I can navigate without the mouse.

### Messaging
12. As a user, I want to see Messages in a scrollable, virtualized list, so that large Channel histories load smoothly.
13. As a user, I want Messages rendered as markdown (bold, italic, headings, lists, code blocks, blockquotes), so that formatted content is legible.
14. As a user, I want @mentions to appear as highlighted, clickable references to the identified Persona, so that I know when I'm being addressed.
15. As a user, I want to type a Message in a multi-line composer and send it with Enter, so that I can compose with line breaks.
16. As a user, I want to edit my last Message by pressing Up in the composer, so that I can fix typos quickly.
17. As a user, I want to edit any of my Messages with a right-click context menu, so that I can correct content after sending.
18. As a user, I want to delete my Messages, so that I can remove content I regret sending.
19. As a user, I want deleted Messages to show a placeholder, so that the conversation flow isn't disrupted by gaps.
20. As a user, I want to see when Messages were sent (timestamp), so that I understand the conversation timing.
21. As a user, I want new Messages to auto-scroll the view to the bottom, so that I always see the latest content.
22. As a user who has scrolled up to read history, I want a "jump to bottom" button when new Messages arrive, so that auto-scroll doesn't interrupt my reading.

### Reactions
23. As a user, I want to react to a Message with an emoji, so that I can express sentiment without typing.
24. As a user, I want to remove my Reaction, so that I can correct an accidental emoji.
25. As a user, I want to see existing Reactions on Messages with counts, so that I can gauge community sentiment.
26. As a user, I want to pick from a grid of recently-used emojis, so that I can react quickly.

### Presence
27. As a user, I want to see Presence indicators (Online/Idle/DND/Offline) next to Persona names in the Member List and DM list, so that I know who is available.
28. As a user, I want to set my Status to DND or Invisible, so that I can control my visibility.
29. As a user, I want my Presence to be kept accurate via automatic Heartbeat, so that I don't have to manually signal that I'm online.

### Notifications
30. As a user with Whispr minimized or unfocused, I want to receive a desktop Notification when I am @mentioned, so that I don't miss directed messages.
31. As a user with Whispr minimized or unfocused, I want to receive a desktop Notification when I receive a new DM, so that I can respond promptly.

### Window & Platform
32. As a macOS user, I want Whispr to stay in the dock after I close the window, so that I can reopen it quickly.
33. As a Linux user, I want Whispr to minimize to the system Tray Icon when I close the window, so that it stays running for Notifications.
34. As a Windows user, I want Whispr to minimize to the system Tray Icon when I close the window, so that it stays running for Notifications.
35. As a user, I want to resize the panels (Guild sidebar, Channel list, Message area, Member list), so that I can customize the layout to my screen.

### Theming
36. As a user, I want the client to follow my OS light/dark preference automatically, so that it matches my system.
37. As a user, I want to manually toggle between dark and light themes, so that I can override the system preference.

### Settings & Persistence
38. As a user, I want my Session Token to survive app restarts, so that I stay logged in.
39. As a user, I want my Message history and Guild/Channel structure cached locally, so that the client loads instantly on relaunch.
40. As a user, I want my theme preference and panel sizes persisted across sessions, so that I don't have to reconfigure.

## Implementation Decisions

### Architecture

**Two-crate Cargo workspace**: `whispr-core` and `whispr`. `whispr-core` is a pure Rust library with no GUI dependencies — it wraps the Echo SDK, manages the Echo Model (reactive state), persists Session Tokens in the platform keychain, and maintains a SQLite Cache. `whispr` is the gpui-based binary that renders all views, depends on `whispr-core`, and owns the window lifecycle. This separation makes the entire domain and persistence layer testable without a windowing environment.

**Echo Model**: A single reactive model struct (`EchoModel`) that owns the `EchoClient` and holds all cached state: Guild list, Channel trees, Message histories (per-Channel), Persona lists (per-Guild), Presence data (per-Identity), and the current Session. All views query this model. A single background async task owns the `EchoClient`, consumes Gateway events (`MessageCreated`, `MessageEdited`, `ReactionAdded`, `PresenceUpdated`, etc.), and pushes state updates into the `EchoModel` via gpui's `cx.update_model()`. The task also manages Heartbeat emission, reconnection with exponential backoff, and Gateway status tracking.

**Session persistence**: The Session Token from Echo's `LoginResponse` is stored in the platform keychain (macOS Keychain, Linux secret-service, Windows Credential Manager). On startup, `EchoModel` attempts to restore the token; if valid, it opens the Gateway stream and loads state. If expired or missing, the Login Sheet appears. The token is never written to disk unencrypted.

**SQLite Cache**: Messages, Channel/Guild metadata, Persona lists, and user preferences are persisted in a local SQLite database. On startup, cached data is loaded instantly into the `EchoModel` while the Gateway stream connects. Once the Gateway delivers fresh data, the cache is updated. This provides zero-latency startup — the user sees their last known state immediately. Preferences (theme, panel sizes, last-selected Guild/Channel) are also stored here.

**Window architecture**: Single main window with four resizable panels (Dock layout from gpui-component). The Stream popout (voice/video) is deferred to v2 and will use PiP overlay, not a separate window. On macOS, closing the window keeps the app in the dock. On Linux and Windows, closing the window minimizes to the system Tray Icon, keeping Notifications active.

**Theme system**: Built on gpui-component's `Theme` infrastructure. Two shipped themes: dark and light. The default follows the OS preference with a manual override. The theme system is structured to allow additional custom themes (and window transparency) in v2.

**Mention rendering**: The Echo Protocol delivers Message content as raw markdown. Whispr post-processes markdown text to detect `@identity_id` patterns, resolves them to display names via cached Persona data, and renders them as highlighted clickable inline elements. This is the only area where Whispr extends beyond gpui-component's built-in markdown renderer.

**Keyboard Shortcuts**: Hardcoded defaults in v1 (rebindable in v2): Enter sends, Shift+Enter inserts newline, Up edits last Message, Escape marks Channel read, Ctrl+K/Cmd+K opens quick-switcher, Ctrl+Shift+[/] cycles Guilds. Modifier key is Ctrl on Linux/Windows, Cmd on macOS.

**Desktop Notifications**: Triggered for @mentions directed at the local Identity and incoming DMs, only when the window is unfocused or minimized. Implemented via `notify-rust` for cross-platform OS-native notifications.

**Layout**: Discord-inspired 4-panel layout using gpui-component's Dock system with resizable splits:
- Leftmost: Guild icon sidebar (vertical strip, ~48px wide)
- Left: Channel list (tree with collapsible categories, DM list at bottom)
- Center: Message panel (VirtualList of messages on top, multi-line composer at bottom)
- Right: Member list (Persona names with Presence indicators, sorted by Role then alphabetically)

### Module Breakdown

**whispr-core crate** (pure Rust, fully testable without GUI):

- `EchoModel` (deep module): Wraps `EchoClient`. Holds all reactive state as a gpui `Model`. All views read from this; the event loop writes to it. Interface: getters for Guild list, Channel tree, Messages (paginated, per-Channel), Personas, Presence, current Session; mutation methods called only by the event loop.
- `SessionStore` (deep module): Platform keychain read/write for Session Token. `restore() -> Option<Session>`, `store(session)`, `clear()`. Abstraction over per-platform keychain APIs.
- `MessageCache` (deep module): SQLite-backed. `load_channel_messages(channel_id)`, `insert_message(msg)`, `get_guilds()`, `set_preference(key, value)`. Used by `EchoModel` for startup hydration.
- `EventLoop` (deep module): Async task spawned at startup. Owns the `EchoClient`, calls `echo.events().recv()` in a loop, dispatches each event to `EchoModel.update()`. Manages Heartbeat interval, reconnection with backoff, and Gateway status transitions.
- `MentionParser` (shallow module): `parse(content: &str) -> Vec<Mention>`. Detects `@identity_id` in markdown, resolves to display names from a Persona lookup table.

**whispr crate** (gpui views):

- `App` (shallow): Binary entry point. Initializes gpui-component, creates the `EchoModel`, opens the main window, manages Tray Icon lifecycle.
- `MainLayout` (deep): 4-panel Dock layout with resizable splits. Owns the `EchoModel` reference and passes it to child views. Handles panel size persistence.
- `GuildSidebar` (shallow): Vertical list of Guild icon buttons. Unread indicator badges. Click to select active Guild. Signals `EchoModel` to switch context.
- `ChannelList` (shallow): Collapsible category sections containing Channel items. DM section below Guild channels. Click to select active Channel.
- `MessagePanel` (deep): Top: gpui-component `VirtualList` rendering `MessageBubble` items. Bottom: gpui-component `input` widget as multi-line composer. Handles send (Enter), edit (Up), and scrolling behavior (auto-scroll with "jump to bottom" when scrolled up).
- `MemberList` (shallow): Scrollable list of Persona entries. Each entry: display name, Role color, Presence indicator. Sorted by Role hierarchy then alphabetically.
- `LoginSheet` (shallow): gpui-component `sheet` containing username/password fields, optional TOTP input, "Register" toggle. Calls `SessionStore` on submit. Appears when no valid Session Token exists.
- `MessageBubble` (deep): Renders one Message. Author avatar + display name + timestamp header. Markdown body via `MentionParser` post-processing. Reactions row below. Edit/delete state. Context menu.
- `ReactionPicker` (shallow): Emoji grid `popover`. Recently-used emoji quick-bar. Calls `EchoModel.messaging().add_reaction()` / `remove_reaction()`.
- `PresenceIndicator` (shallow): Colored dot rendering Online (green), Idle (yellow), DND (red), Offline (gray). Pure visual component.
- `Theme` (shallow): Dark/light color definitions using gpui-component's `ThemeColor`. OS preference listener. Manual toggle exposed via settings.

## Testing Decisions

**What makes a good test**: Test external behavior (what the user or the SDK sees), not implementation details. For `whispr-core`: call public methods and assert on the observable state. For `whispr`: render views via gpui's `test-support` feature and assert on the rendered element tree.

**`whispr-core` gets full unit test coverage**. All modules in this crate have no GUI dependency (no gpui), so they can be tested with standard Rust `#[test]` functions. The Echo SDK already exposes a `Transport` trait for mocking — test helpers can inject mock implementations that return canned `EchoEvent` values, simulate reconnection, and verify that `EchoModel` state transitions correctly.

Specific test targets:
- `EchoModel`: Test that `send_message()` dispatches to the SDK, that `MessageCreated` events append to the correct Channel's message list, that `PresenceUpdated` events update the correct Persona's status.
- `SessionStore`: Test keychain read/write with mock platform APIs, test expired-token detection flow.
- `MessageCache`: Test SQLite read/write round-trips, test that startup hydration produces identical state to what was cached.
- `EventLoop`: Test heartbeat interval timing (with `tokio::time::pause()`), test reconnection backoff sequence, test that all event types are dispatched to the model.
- `MentionParser`: Test parsing of various mention formats, test fallback when Persona not found in cache.

**`whispr` gets targeted view tests**. gpui's `test-support` feature allows mounting views without a real window. Priority targets:
- `MessagePanel`: Test that sending a Message clears the composer, that pressing Up populates the composer with the last Message, that new Messages auto-scroll.
- `MessageBubble`: Test that markdown renders correctly, that @mentions resolve, that edit/delete states are displayed.
- `LoginSheet`: Test form validation, test that successful login dismisses the sheet.

**Prior art**: The existing `echo-sdk` crate has 37 mock-based tests. The `echo-client` REPL has 31 mock-based tests using trait interfaces. Whispr follows the same pattern: inject mock implementations behind trait boundaries to test behavior without a running Echo Server.

## Out of Scope

All deferred to v2 or later:

- **Streams** (voice/video/screen share): WebRTC signaling and audio/video capture across three Platforms is a major sub-project.
- **Search**: The Echo Search service exposes `SearchMessages`, `SearchChannels`, `SearchGuilds`. Deferred.
- **Role and Permission management**: Guild admin features (create/delete Roles, assign/unassign, set Permission Overrides). Users can see their effective Permissions (for UI gating) but cannot manage them.
- **File upload / Attachments**: Drag-and-drop upload, attachment preview, inline images. The Echo Storage service is fully built; just needs client-side UI.
- **Stream popout (PiP)**: A floating overlay for active voice/video streams. Deferred alongside Streams.
- **Rebindable Keyboard Shortcuts**: All shortcuts are hardcoded defaults. A settings file for rebinding comes in v2.
- **Custom themes beyond dark/light**: The theme system is designed to be extensible; additional themes will be added in v2.
- **Drag-and-drop Guild/channel reordering**: Initial Guild and Channel ordering follows the server's order. Drag reorder is a v2 UX feature.
- **Markdown editing preview**: The composer is a plain text input; a preview pane is a v2 enhancement.
- **Federation**: Echo's cross-server federation is itself a deferred protocol feature.

## Further Notes

**Dependency pinning**: gpui-component and gpui (Zed) are consumed via git dependencies tracking their default branches. Both projects are under active development. Whispr should pin to specific revisions in `Cargo.toml` once the build stabilizes to avoid upstream breakage. The current skeleton uses unpinned git URLs to get the initial build working.

**Echo Protocol**: Whispr speaks exclusively through `echo-sdk`. All RPC names, field names, and types come from the Echo Protocol's `.proto` files. The Protocol is the single source of truth — Whispr makes no assumptions about wire format.

**Platform keychain**: The `SessionStore` module needs per-platform implementations. `keyring` crate covers macOS (Keychain) and Linux (secret-service via dbus). Windows (Credential Manager) may need a separate crate or direct Win32 API calls. This is an implementation detail for the `SessionStore` deep module.

**Virtual list message rendering**: gpui-component's `VirtualList` handles variable-height items. Since MessageBubbles vary in height (some Messages are one line, others contain large code blocks), the virtual list must support dynamic height estimation. This is the primary performance challenge in the MessagePanel — a lazy-loading virtual list that doesn't jank when scrolling through thousands of Messages.

**Connection resilience**: The `EventLoop` must handle: initial connection failure (server down), mid-session disconnection (network blip), Session expiry (token revoked server-side), and Gateway stream errors. Each case has a distinct recovery path — the model must surface the correct state so the UI can display appropriate messaging ("Connecting...", "Reconnecting (attempt 3)...", "Session expired — please login").
