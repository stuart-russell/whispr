# 12 — Mention rendering + desktop notifications

Status: ready-for-human ✓ scaffolding-complete

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Two features sharing the mention detection pipeline:

**Mention rendering**: Create the `MentionParser` module in `whispr-core`. It post-processes Message markdown content to detect `@identity_id` patterns (exact format depends on how Echo encodes mentions — confirm against the Echo Protocol). Resolve each mention to a display name via cached Persona data from `EchoModel`. The `MessageBubble` view renders mentions as highlighted, clickable inline spans. Clicking a mention could navigate to that Identity's profile (deferred — just visual for v1). Unresolvable mentions (Persona not in cache) fall back to showing the raw identity_id.

**Desktop notifications**: When Whispr's window is unfocused or minimized, check incoming `MessageCreated` events for @mentions of the local Identity or new DMs. If matched, fire a platform-native notification via the `notify-rust` crate. Notification body shows the author's display name and a snippet of the Message content (first 100 chars). Clicking the notification focuses the Whispr window and navigates to the relevant Channel/DM.

## Acceptance criteria

- [ ] `MentionParser::parse()` detects @identity_id patterns and resolves to display names
- [ ] Mentions render as highlighted, clickable spans in Message body
- [ ] Unresolvable mentions fall back to showing raw identity_id
- [ ] Notification fires for @mentions when window is unfocused (test manually)
- [ ] Notification fires for new DMs when window is unfocused
- [ ] Notification includes author name + message snippet
- [ ] Clicking notification focuses window and navigates to relevant Channel
- [ ] No notifications fire when window is focused

## Blocked by

- #09 (MessagePanel — mentions render in MessageBubble, notifications triggered from incoming Messages)
- #19 (Reactive pipeline — mentions and notifications depend on live message events)
