# Sync is an outside tool on the notes directory, not code in the Pad

Notes must match on each Machine of a user, so that a Note written on one Machine is there on the others. We sync the notes directory with Syncthing, which the user runs on each Machine. The Pad has no network code. Notes are already plain files, Syncthing keeps mtimes, and the need is a Handoff, not live co-editing. Peer-to-peer sync also keeps Locality, because no third party holds or relays the Notes.

The Pad must behave well when Sync changes files under it:

- It must treat Syncthing's conflict files as Conflict copies, not as Notes.
- It must drop a Note that another Machine deleted.
- It must keep the list in mtime order when Sync adds or changes Notes.

## Considered Options

- **Sync built into the Pad** (a server, or peer-to-peer code in the app). Rejected: it adds networking, auth, and merge code to a small app, and gives nothing extra for a Handoff.
- **A private git repo as an always-on relay.** Rejected: a third party holds the Notes, and git does not keep file mtimes, so each pull would change the newest-first order.
- **A paid always-on server.** Rejected: it costs money. It is not necessary for a Handoff between Machines that are often on at the same time.

## Consequences

- Sync happens only while both Machines are on. A Machine that is off does not get the Notes of the other until both are on.
- A Note changed on both Machines before they sync gives a Syncthing conflict file.
