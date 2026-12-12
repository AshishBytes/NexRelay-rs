NexRelay Portable Edition (Windows)
====================================

Contents:
- nexrelay-desktop.exe : Windows Inbox GUI
- nexrelay.exe         : Command-line sender/receiver and loopback utility
- portable.txt         : Marker enabling portable data storage
- README.md / LICENSE  : Project documentation and MIT license

How portable mode works:
Because `portable.txt` sits next to `nexrelay-desktop.exe`, NexRelay stores
`inbox.sqlite3`, app settings, and received files in `./data` inside this
extracted folder rather than `%LOCALAPPDATA%\NexRelay`.

Notes:
- Device pairing identities and peer certificates remain protected by Windows
  Credential Manager for your Windows user account.
- Move the entire folder (including `./data` and `portable.txt`) together when
  relocating your portable workspace.
- Windows SmartScreen may show a prompt because release binaries do not carry
  a paid Authenticode signature yet. Verify checksums with `SHA256SUMS.txt`
  attached to the GitHub Release before running.
