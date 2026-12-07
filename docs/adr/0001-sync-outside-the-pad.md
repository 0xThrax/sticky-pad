# Sync is an outside tool on the notes directory, not code in the Pad

Notes must match on the laptop and the desktop, so that a Note written on one Machine is there on the other. We sync the notes directory with Syncthing, which the user runs on each Machine. The Pad has no network code. Notes are already plain files, Syncthing keeps mtimes, and the need is a Handoff, not live co-editing. Peer-to-peer sync also keeps Locality, because no third party holds or relays the Notes.

The Pad must behave well when Sync changes files under it:

- It must treat Syncthing's conflict files as Conflict copies, not as Notes.
- It must drop a Note that another Machine deleted.
- It must keep the list in mtime order when Sync adds or changes Notes.

## Considered Options

- **Sync built into the Pad** (a server, or peer-to-peer code in the app). Rejected: it adds networking, auth, and merge code to a small app, and gives nothing extra for a Handoff.
- **A private git repo as an always-on relay.** Rejected: a third party holds the Notes, and git does not keep file mtimes, so each pull would change the newest-first order.
- **A paid always-on server.** Rejected: it costs money. It is not necessary, because the laptop and the desktop are on at the same time on most evenings.

## Consequences

- Sync happens only while both Machines are on. If the laptop does not come home, the desktop does not get its Notes that day.
- A Note changed on both Machines before they sync gives a Syncthing conflict file.
