# Security

## Report a problem

Report a security problem in private. Do not open a public issue.

1. Go to the **Security** tab of this repository.
2. Click **Report a vulnerability**.
3. Write what the problem is, how to cause it, and what it lets an attacker do.

You get an answer when the report has been read. A fix goes into the next
release, and the CHANGELOG says what it fixes.

## Supported versions

Only the latest release gets security fixes.

## Scope

Sticky Pad has no network code. These parts are in scope:

- The pad reads and writes files in the notes directory, including `.trash/`
  and the conflict copies.
- The pad takes a lock file in `$XDG_RUNTIME_DIR`, or in `/tmp` if that
  variable is not set.
- `sticky-pad-toggle` runs `hyprctl` and starts the pad.
- The release workflow builds and publishes the release archives.

Syncthing and Hyprland are not part of this project. Report their problems to
those projects.
