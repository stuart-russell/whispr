# 13 — DM conversations

Status: ready-for-human ✓ scaffolding-complete

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Enable direct message conversations. DMs are Echo Channels with `type: DM` and no parent Guild. They already appear in the ChannelList (DM section created in #08) — this issue makes them fully functional:

- Opening a DM from the DM list loads its Messages in MessagePanel (same as any Channel).
- The MemberList shows the other participant(s) with their Presence.
- Starting a new DM: an "Open DM" button or command calls `EchoModel.messaging().open_dm(identity_ids)`. For v1, this can be triggered from the MemberList (right-click a Persona → "Message") or from a mention click (#12).
- DM Channels behave identically to Guild Channels for messaging — send, receive, reactions, edit, delete.

## Acceptance criteria

- [ ] Selecting a DM conversation from the DM list loads Messages in MessagePanel
- [ ] MessagePanel sends Messages to DM Channels identically to Guild Channels
- [ ] MemberList shows DM participant(s) with Presence
- [ ] Right-click Persona in MemberList → "Message" opens or creates a DM Channel
- [ ] DM Messages receive and display normally via Gateway events
- [ ] New DMs from other Identities appear in the DM list reactively

## Blocked by

- #08 (ChannelList — DMs rendered in the DM section)
- #09 (MessagePanel — Messages rendered for DM Channels)
- #19 (Reactive pipeline — DM events must flow reactively)
