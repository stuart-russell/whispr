# 11 — Reactions (add/remove + picker)

Status: ready-for-human ✓ scaffolding-complete

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Add reaction support to `MessageBubble`:

**Display**: Below each Message body, render existing Reactions as emoji + count badges. A Reaction added by the current Identity is visually distinct (highlighted border). Reactions update reactively when `ReactionAdded` or `ReactionRemoved` Gateway events arrive.

**Picker**: An "add reaction" button appears on each Message (visible on hover or always-visible — designer's choice). Clicking it opens a gpui-component `popover` containing an emoji grid. The grid shows recently-used emojis in a quick-bar at top, then a browsable emoji set below. Selecting an emoji calls `EchoModel.messaging().add_reaction()`. Clicking your own Reaction removes it via `remove_reaction()`.

## Acceptance criteria

- [ ] Existing Reactions render below each Message as emoji + count badges
- [ ] Reactions by the current Identity are visually distinct
- [ ] "Add reaction" button appears on Messages
- [ ] Emoji picker popover opens with a grid of emojis
- [ ] Selecting an emoji adds a Reaction (calls SDK, updates UI optimistically)
- [ ] Clicking own Reaction removes it
- [ ] Incoming `ReactionAdded`/`ReactionRemoved` via Gateway update the display
- [ ] Recently-used emojis appear in quick-bar

## Blocked by

- #09 (MessagePanel — Reactions render on MessageBubble within the panel)
- #19 (Reactive pipeline — reactions must update reactively via ModelEvent)
