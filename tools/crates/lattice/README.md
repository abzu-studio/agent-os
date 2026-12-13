# lattice

Your files as a living graph (module `lattice`): every folder and file is a
node linked to the folder it is in, laid out by a force simulation you can
drag, pan and zoom, like a map of your disk. Shares on the network (SMB,
SFTP, WebDAV, FTP) hang from the same graph, found on the local network or
saved by address.

![Lattice: home, pictures and projects opened into their files, a NAS share on the network, Pictures lit with its neighbours](lattice.png)

## Use it

- **Super+G** opens or closes it (or *Lattice* in the launcher).
- **Click a folder** to open it into its files; click it again to close it.
  A long folder shows 150 entries and a *+N more* node for the rest.
- **Double-click a file** to open it with its app; **right-click** a file or
  a local folder to open it in its app or the file manager. A file on a share
  is fetched into `~/.cache/lattice` first.
- **Hover** a node to light it and its neighbours; names fade in as you zoom.
- **Drag** a node to move it (the rest follows), drag the space to pan,
  **scroll** to zoom, **F** or **Fit** to see everything.
- Keys: Tab walks the nodes, Enter opens, Backspace closes a folder or steps
  up, +/- zoom, Esc clears the selection, then closes.

## Shares on the network

At start, and with **Scan network**, Lattice asks the local network (mDNS)
who shares files: Samba and Windows file servers that announce themselves,
NAS boxes, Macs with file sharing, SSH servers, WebDAV and FTP servers. Each
answer is a node under *Network*; click it to browse it.

For a share that wants a sign-in, or one that doesn't announce itself, use
**Add share** (or `lattice add` in a terminal):

```
smb://nas/                     a Samba or Windows server: its shares are listed
smb://ana@192.168.1.5/photos   one share, as ana
sftp://me@server/~             SSH: your keys, agent and ~/.ssh/config work
davs://cloud.example.org/remote.php/dav/files/me   WebDAV (Nextcloud and others)
ftp://host/
```

The password is typed into the system's own no-echo prompt and kept in the
keyring (rclone-obscured), never in a file. Saved shares live in
`~/.config/lattice/shares`; `lattice remove <url>` forgets one and its
password. SFTP without a saved password uses the system's `ssh`, so a host
must be known (connect once with `ssh`).

Drives and network folders the system has mounted (`/run/media`, `/mnt`,
NFS, CIFS, sshfs) show up beside Home as places of their own.

## How it stays light

- Nothing runs while the window is closed: no daemon, no mounts.
- A listing on a share is one short `rclone lsjson` run; mDNS discovery is a
  few UDP packets of Lattice's own over 1.5 seconds (no Avahi).
- The layout runs only while it settles, a node is held or the camera
  glides, paced by the compositor's frames; a still or hidden window sleeps
  with no timer.
- Software rendered with the Agent OS kit; one binary, about 1.2 MB.

## Companion app

The Lattice tab shows the same graph on a tablet or laptop: tap a folder to
open it, tap a file then **Open on desktop**, drag nodes, pinch to zoom.

![The Lattice tab of the companion app](companion.png)

## For scripts and agents

```
lattice ls <place>     list a folder (a path or a share URL)
lattice open <place>   open a file with its app on the desktop
lattice find           shares answering on the local network, as JSON
lattice shares         saved shares
```
