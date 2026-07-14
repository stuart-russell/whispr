# 09 — MessagePanel — send + receive + markdown

Status: ready-for-human ✓ completed

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Populate the center panel with two components:

**Message list (top)**: A gpui-component `VirtualList` rendering `MessageBubble` views for the active Channel's Messages, loaded from `EchoModel`. New Messages auto-scroll to the bottom. When the user scrolls up to read history, a "jump to bottom" button appears when new Messages arrive. Messages render markdown via gpui-component's markdown renderer. @mentions are rendered as plain text for now (enriched in #12).

**Message composer (bottom)**: A gpui-component `input` widget configured as a multi-line text area. Enter sends the current content via `EchoModel.messaging().send_message()`. Shift+Enter inserts a newline. The composer clears after a successful send. Placeholder text: "Message #channel-name".

Load Messages on Channel switch: call `EchoModel` to fetch Messages for the selected Channel (from cache or server), then render.

## Acceptance criteria

- [x] VirtualList renders Messages for the active Channel
- [x] Each Message shows author name, timestamp (placeholder "now" — no proto timestamp field), and markdown body
- [x] New Messages received via Gateway auto-scroll to bottom (when already at bottom)
- [x] "Jump to bottom" button appears when scrolled up and new Messages arrive
- [x] Composer sends Message on Enter, clears after send
- [x] Shift+Enter inserts newline in composer
- [x] Sending with empty composer is a no-op (no empty Messages)
- [x] Switching Channels loads that Channel's Messages
- [x] Messages render markdown: bold, italic, code blocks, lists
- [x] Deleted Messages show "[message deleted]" placeholder

## Blocked by

- #02 (EchoModel — needs message send/receive)
- #05 (MainLayout — renders inside the center dock panel)
- #06 (MessageCache — Messages loaded from cache on Channel switch)
- #07 (EventLoop — incoming Messages arrive via Gateway events)
- #19 (Reactive pipeline — messages must update reactively via ModelEvent)
