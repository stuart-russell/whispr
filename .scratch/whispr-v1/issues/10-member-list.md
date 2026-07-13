# 10 — Member list + presence indicators

Status: ready-for-human ✓ scaffolding-complete

## Parent

`.scratch/whispr-v1/PRD.md`

## What to build

Populate the right panel with a scrollable list of Personas for the active Guild (or DM participants). Each entry shows: display name, Role color (as a colored dot or text color), and a `PresenceIndicator` — a colored circle: green (Online), yellow (Idle), red (DND), gray (Offline). The list is sorted by Role hierarchy (highest first), then alphabetically within each Role.

Presence data comes from `EchoModel` which is updated by the EventLoop via `PresenceUpdated` events. When Presence changes, the indicator re-renders reactively.

For DMs: the member list shows the other participant with their Presence.

## Acceptance criteria

- [ ] Member list renders Personas for the active Guild
- [ ] Each entry shows display name and PresenceIndicator
- [ ] PresenceIndicator color matches actual Presence: green=Online, yellow=Idle, red=DND, gray=Offline
- [ ] List is sorted by Role then alphabetically
- [ ] Presence updates from Gateway events cause the indicator to re-render
- [ ] DM view shows the other participant
- [ ] List is scrollable for large Guilds

## Blocked by

- #02 (EchoModel — needs Persona and Presence data)
- #05 (MainLayout — renders inside the right dock panel)
- #07 (EventLoop — Presence updates arrive via Gateway events)
- #19 (Reactive pipeline — presence must update reactively via ModelEvent)
