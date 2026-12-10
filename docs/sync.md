# Sync between machines

Sticky Pad has no sync of its own. To have the same notes on two machines, sync
the notes directory with [Syncthing](https://syncthing.net/). Syncthing copies
the files directly between your machines, so no server or cloud holds your
notes. [ADR 0001](adr/0001-sync-outside-the-pad.md) says why.

Sync is for a handoff: you write on one machine, and the other machine has the
notes a few seconds after both are on. It is not live co-editing. Syncthing
copies files only while both machines are on at the same time.

## Set up Syncthing

Do these steps on each machine. Back up the notes directory first. The first
sync merges the notes of both machines into one list.

1. Install Syncthing and start it as a user service:

   ```sh
   sudo pacman -S syncthing
   systemctl --user enable --now syncthing.service
   ```

2. Open the Syncthing ports in the firewall. Omarchy turns on `ufw`, which
   blocks them. Port 22000 carries the sync. Port 21027 finds the other
   machine on your network.

   ```sh
   sudo ufw allow 22000/tcp
   sudo ufw allow 22000/udp
   sudo ufw allow 21027/udp
   ```

3. Open the Syncthing web UI at <http://127.0.0.1:8384>.
4. Optional, to keep all traffic between your own machines: in **Actions >
   Settings > Connections**, turn off **Global Discovery**, **Enable
   Relaying**, and **Enable NAT traversal**. Keep **Local Discovery** on.
5. In **Add Remote Device**, enter the device ID of the other machine. The ID
   is in **Actions > Show ID** on that machine. If you did step 4, set
   **Addresses** on the **Advanced** tab, for example `tcp://192.0.2.10:22000`.
   You can add a second address, for example a VPN host name, to connect when
   the machines are not on the same network.
6. In **Add Folder**, set:
   - **Folder ID**: `sticky-pad-notes`. Use the same ID on both machines.
   - **Folder Path**: `~/.local/share/sticky-pad/notes`, or your
     `STICKY_PAD_DIR`.
   - **Sharing**: select the other machine.
   - **Ignore Patterns**: the line below. It skips the temporary files of a
     save.

     ```text
     .*.tmp
     ```

Sync the full directory, `.trash/` included. Then a note that you trash on one
machine also goes to the trash on the other machine.

Optional: in the **File Versioning** tab of the folder, select **Trash Can File
Versioning**. Syncthing then keeps a copy of each file that sync changes or
deletes.

## What the pad does with sync

- **A note from the other machine** shows when the pad appears, in its place by
  date. `Ctrl+PageUp` and `Ctrl+PageDown` reach it.
- **A note trashed or deleted on the other machine** leaves the list. If you
  had unsaved text in it, the pad saves that text again.
- **A note changed on both machines before they synced** gives a Syncthing
  conflict file, `<name>.sync-conflict-<date>-<time>-<id>.md`. The pad does
  not show it as a note. The footer names it once each time the pad starts.
  Merge the two versions by hand, then delete the conflict file.

The order of the list comes from the modified time of each file. The clock of
the machine that wrote the file sets that time, so keep the clocks of both
machines correct. Omarchy does this by default.
