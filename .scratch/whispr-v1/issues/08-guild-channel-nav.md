# 08 — Guild + channel navigation (sidebar + tree)

Status: ready-for-human ✓ completed

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Replace the placeholder panels from #05 with interactive navigation views:

**GuildSidebar** (leftmost panel): A vertical list of Guild icon buttons. Each button shows the Guild's initial letter or icon. Active Guild is highlighted. Unread indicator (colored dot or badge) when the Guild has new Messages. Clicking a Guild switches the active context in `EchoModel`, which re-renders the ChannelList and MessagePanel. A "plus" button at the bottom opens a create-Guild dialog (deferred — just a placeholder button for v1).

**ChannelList** (left panel): A tree of Channels for the active Guild, grouped by category (collapsible sections). DMs are listed in a separate section at the bottom. Active Channel is highlighted. Clicking a Channel switches the active context. Unread indicators per Channel.

Both views read from `EchoModel` and react to model changes. Use gpui-component `list` and `tree` widgets.

## Acceptance criteria

- [ ] GuildSidebar renders icons for all Guilds from `EchoModel`
- [ ] Clicking a Guild icon updates the active Guild in the model
- [ ] Unread indicator appears on Guilds with unseen Messages
- [ ] ChannelList renders Channels grouped by category for the active Guild
- [ ] DM conversations listed separately below Guild Channels
- [ ] Clicking a Channel updates the active Channel in the model
- [ ] Active Guild and Channel are visually highlighted
- [ ] Sidebar and list respond to model changes (e.g., new Guild joined, Channel created)

## Blocked by

- #02 (EchoModel — needs Guild/Channel data to render)
- #05 (MainLayout — renders inside the dock panels)
