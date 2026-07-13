# 14 — Edit + delete messages

Status: ready-for-human ✓ scaffolding-complete

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Add edit and delete capabilities to `MessageBubble`:

**Edit**: Pressing `Up` in the composer when it's empty populates the composer with the last sent Message's content and switches to edit mode. In edit mode, pressing Enter sends the edit via `EchoModel.messaging().edit_message()`; pressing Escape cancels and clears the composer. Additionally, right-clicking any of the user's own Messages shows a context menu with "Edit" which enters edit mode for that specific Message. Edited Messages show an "(edited)" indicator.

**Delete**: Right-click context menu on own Messages also shows "Delete". Selecting it calls `EchoModel.messaging().delete_message()`. The `MessageBubble` transitions to showing "[message deleted]" placeholder. A confirmation dialog before deletion is not required for v1 — single click deletes.

**Context menu**: Use gpui-component `menu` widget for the right-click menu on own Messages. The context menu also exposes "Copy Text" (copy markdown content to clipboard via gpui-component's `clipboard`).

## Acceptance criteria

- [ ] Pressing Up in empty composer loads last sent Message content in edit mode
- [ ] Enter in edit mode sends the edit and exits edit mode
- [ ] Escape in edit mode cancels and clears composer
- [ ] Right-click own Message → "Edit" enters edit mode for that Message
- [ ] Right-click own Message → "Delete" deletes the Message
- [ ] Deleted Messages show "[message deleted]" placeholder
- [ ] Edited Messages show "(edited)" indicator
- [ ] Incoming `MessageEdited` and `MessageDeleted` via Gateway update the display
- [ ] Context menu includes "Copy Text" option

## Blocked by

- #09 (MessagePanel — edits/deletes happen within MessageBubble in the panel)
- #19 (Reactive pipeline — edit/delete events must update views reactively)
