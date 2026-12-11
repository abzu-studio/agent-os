# aosdrop

AirDrop for Agent OS (module `airdrop`): send files and links to iPhones,
iPads and Macs nearby, and receive from them, with nothing to install on the
Apple side.

![AirDrop on the companion app: receiving for 7 more minutes, an iPhone asking to send two photos, and what was sent and received](companion.png)

Apple's radio link (AWDL) and the AirDrop protocol come from
[Owly](https://github.com/t4t5/owly) (package `owly`, MIT, Rust), which runs
AWDL in userspace on ordinary Wi-Fi cards. aosdrop is the desktop around it:
when to hold the radio, prompts, the device picker and the companion tab.

## Use it

- **Receive:** `aosdrop on` (or the palette's *AirDrop: receive for 10
  minutes*, or the companion app's AirDrop tab). For 10 minutes this computer
  shows up in the share sheet of Apple devices set to **Everyone for 10
  Minutes**. Each transfer asks first: a notification with Accept and
  Decline, also answerable from the companion app. Files land in
  `~/Downloads`; links are offered to open. `aosdrop off` stops early.
- **Send:** right-click files in Dolphin, **AirDrop**, or `aosdrop send
  FILE...` (`--url URL...` for links). A picker (aospal) lists the devices as
  they answer; pick one. The receiving iPhone or Mac must be set to Everyone.
- `aosdrop status` prints the state as JSON.

## What to expect

- **Wi-Fi card.** It needs one Owly supports: see its
  [hardware table](https://github.com/t4t5/owly#supported-hardware) and run
  `owly doctor`. Many Intel, Realtek and MediaTek cards work.
- **Exclusive mode.** On most Intel cards, Wi-Fi is down while AirDrop holds
  the radio (10 minutes visible, or one send). Wired networking is not
  affected; on Wi-Fi alone, the connection comes back when AirDrop ends.
- **Speed.** Intel cards run AirDrop on channel 6: a 2.4 MB photo takes
  10-17 s. Shared-mode cards (MediaTek MT7925, several Realtek) are faster
  and keep Wi-Fi up.
- **Everyone only.** Contacts Only needs Apple-issued certificates no Linux
  tool has, so the Apple device must be set to Everyone.

## How it works

```
Dolphin / palette / companion ──unix socket──> aosdrop (on demand) ──pipes──> owly CLI ──D-Bus──> owlyd (radio)
                                                  └── notifications (Accept/Decline) ── aoslive
```

- **On demand.** systemd holds `$XDG_RUNTIME_DIR/aosdrop.sock`
  (`aosdrop.socket`) and starts aosdrop on the first command. aosdrop runs
  `owly radio up` only while visible, browsing or sending, `owly receive`
  only while visible, and exits half a minute after the radio is given back.
  owlyd doesn't exit by itself, so aosdrop stops it then (a polkit rule,
  `dotfiles/etc/polkit-1/rules.d/50-aosdrop.rules`, allows exactly that).
- **Owly's CLI.** aosdrop reads its JSON Lines events (`--json`, after
  Owly 0.5.0) and, from 0.5.0 itself, the same events from its text output.
- **One small process.** Single-threaded, blocked in `poll(2)` over the
  socket, Owly's JSON Lines pipes and the session bus. Notifications go
  straight to `org.freedesktop.Notifications` with aosblue's D-Bus client.
- **Firewall.** `dotfiles/etc/nftables.conf` lets Owly's receiver (TCP 8771)
  in on the AWDL link only, from link-local addresses.
- **Received history.** The last 30 received files and links are kept in
  `~/.local/state/aosdrop/received` for the companion tab.

The socket takes one line per connection: `on SECONDS`, `off`, `toggle`,
`accept ID`, `decline ID`, `browse`, `send DEVICE<TAB>FILE...`,
`url DEVICE<TAB>URL...`, `open PATH` (a received one) or `watch`, and answers
with the state as one JSON line (`watch` keeps sending it on every change).

Dependencies: `aosblue` (its D-Bus client), `serde_json` and `rustix`, all
already in the workspace.
