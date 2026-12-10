#!/usr/bin/env python3
"""A fake MPRIS player for testing aoslive: `fake-player.py [seconds]`.
Set FAKE_ART to a file:// or https:// URL to send album art, FAKE_NAME to
own another bus name (aosmusic: org.mpris.MediaPlayer2.mpv.YouTube_Music.instance-1).

Owns org.mpris.MediaPlayer2.aostest, starts Playing, logs every control
call, and flips play/pause or changes track like a real player. Needs only
python-dbus (GLib's loop is driven through ctypes, so no python-gobject).
"""
import ctypes, os, sys, time
import dbus, dbus.service, dbus.mainloop.glib

dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
ROOT, PLAYER, PROPS = "org.mpris.MediaPlayer2", "org.mpris.MediaPlayer2.Player", "org.freedesktop.DBus.Properties"
TRACKS = [("Midnight Drive", "Kaytranada"), ("Pink + White", "Frank Ocean")]


class P(dbus.service.Object):
    def __init__(self, bus):
        super().__init__(bus, "/org/mpris/MediaPlayer2")
        self.status, self.track = "Playing", 0

    def meta(self):
        t, a = TRACKS[self.track]
        return dbus.Dictionary({"xesam:title": t, "xesam:artist": dbus.Array([a], "s"),
                                "mpris:length": dbus.Int64(200_000_000),
                                "mpris:artUrl": os.environ.get("FAKE_ART", "")}, "sv")

    def player(self):
        return {"PlaybackStatus": self.status, "Metadata": self.meta(), "Position": dbus.Int64(30_000_000)}

    @dbus.service.method(PROPS, in_signature="ss", out_signature="v")
    def Get(self, i, k):
        return "SoundCloud" if k == "Identity" else self.player()[k]

    @dbus.service.method(PROPS, in_signature="s", out_signature="a{sv}")
    def GetAll(self, i):
        return self.player() if i == PLAYER else {"Identity": "SoundCloud"}

    @dbus.service.signal(PROPS, signature="sa{sv}as")
    def PropertiesChanged(self, i, ch, inv):
        pass

    def call(self, name):
        print("call", name, flush=True)
        if name == "PlayPause":
            self.status = "Paused" if self.status == "Playing" else "Playing"
            self.PropertiesChanged(PLAYER, {"PlaybackStatus": self.status}, [])
        else:
            self.track = (self.track + 1) % len(TRACKS)
            self.PropertiesChanged(PLAYER, {"Metadata": self.meta()}, [])

    @dbus.service.method(PLAYER)
    def PlayPause(self): self.call("PlayPause")

    @dbus.service.method(PLAYER)
    def Next(self): self.call("Next")

    @dbus.service.method(PLAYER)
    def Previous(self): self.call("Previous")


bus = dbus.SessionBus()
name = dbus.service.BusName(os.environ.get("FAKE_NAME", "org.mpris.MediaPlayer2.aostest"), bus)
p = P(bus)
glib = ctypes.CDLL("libglib-2.0.so.0")
end = time.time() + float(sys.argv[1] if len(sys.argv) > 1 else 30)
while time.time() < end:
    glib.g_main_context_iteration(None, False) or time.sleep(0.02)
