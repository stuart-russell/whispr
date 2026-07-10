# 05 — MainLayout 4-panel dock

Status: ready-for-human ✓ completed

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Build the Discord-style 4-panel layout using gpui-component's `dock` module. Four resizable panels arranged horizontally:

1. **GuildSidebar** (leftmost, ~48px fixed width): vertical icon strip. Start with placeholder icons.
2. **ChannelList** (left, ~200px): placeholder tree. Collapsible categories + DM section.
3. **MessagePanel** (center, flex-grow): placeholder message area on top, placeholder composer at bottom.
4. **MemberList** (right, ~200px): placeholder list.

All four panels are resizable via gpui-component's `dock` drag handles. Panel sizes persist to `MessageCache` (deferred to #6 — initially just use defaults). This is the structural shell; panels are populated with content in #8, #9, #10.

## Acceptance criteria

- [ ] Four horizontal panels render with correct proportions
- [ ] All four panels are resizable via drag handles
- [ ] Panels collapse gracefully when dragged to minimum width
- [ ] Layout fills the window and responds to window resize
- [ ] Each panel contains a placeholder label identifying its role

## Blocked by

- #01 (window scaffold — need a working window)
