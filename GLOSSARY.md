# Sticky Pad

A floating Markdown sticky note for Hyprland. Notes are plain files that the user owns, and each machine keeps its own full copy.

## Language

**Note**:
One Markdown file in the notes directory, shown one at a time in the **Pad**.
_Avoid_: sticky, page, document

**Pad**:
The single resident window that shows and edits **Notes** on one **Machine**.
_Avoid_: app window, sticky

**Machine**:
One computer that runs its own **Pad** and holds a full copy of every **Note**.
_Avoid_: device, host, client

**Sync**:
The copying of **Note** files between **Machines** by a tool outside the **Pad**.
_Avoid_: replication, cloud save

**Handoff**:
Picking up on one **Machine** the **Notes** last edited on another, after **Sync** has copied them.
_Avoid_: live editing, collaboration

**Locality**:
The rule that every **Machine** holds all **Notes** as local files, works offline, and that no third party holds them.
_Avoid_: local-only, offline mode

**Conflict copy**:
A file written beside a **Note** that holds the other version when two versions of that **Note** changed at once.
_Avoid_: duplicate, backup
