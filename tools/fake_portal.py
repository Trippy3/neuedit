"""A stand-in for the desktop's file dialog (org.freedesktop.portal.FileChooser), for smoke.py.

    /usr/bin/python3 -I tools/fake_portal.py FOLDER

Runs on the bus of DBUS_SESSION_BUS_ADDRESS. FOLDER/asked gets a line for each dialog
asked for, with the window it is for. The dialog stays open until FOLDER/answer is there:
the files chosen, a line each, or empty for "cancelled". `!fail` in FOLDER/mode makes the
next request fail instead.
"""
import sys
from pathlib import Path

from gi.repository import Gio, GLib

FOLDER = Path(sys.argv[1])
XML = """<node><interface name="org.freedesktop.portal.FileChooser">
<method name="OpenFile"><arg type="s" direction="in"/><arg type="s" direction="in"/>
<arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
<property name="version" type="u" access="read"/></interface></node>"""


def asked(connection, sender, _path, _interface, _method, parameters, invocation):
    parent, title, options = parameters.unpack()
    mode = FOLDER / "mode"
    with open(FOLDER / "asked", "a") as log:
        log.write(f"{parent} {title}\n")
    if mode.exists():
        mode.unlink()
        invocation.return_dbus_error("org.freedesktop.portal.Error.Failed", "told to fail")
        return
    name = sender.lstrip(":").replace(".", "_")
    handle = f"/org/freedesktop/portal/desktop/request/{name}/{options['handle_token']}"
    invocation.return_value(GLib.Variant("(o)", (handle,)))

    def answer():
        file = FOLDER / "answer"
        if not file.exists():
            return True
        paths = file.read_text().splitlines()
        file.unlink()
        uris = GLib.Variant("as", [GLib.filename_to_uri(path, None) for path in paths])
        response = GLib.Variant("(ua{sv})", (0 if paths else 1, {"uris": uris} if paths else {}))
        connection.emit_signal(sender, handle, "org.freedesktop.portal.Request", "Response", response)
        return False

    GLib.timeout_add(30, answer)


def on_bus(connection, _name):
    interface = Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0]
    connection.register_object("/org/freedesktop/portal/desktop", interface, asked,
                               lambda *_: GLib.Variant("u", 3), None)


Gio.bus_own_name(Gio.BusType.SESSION, "org.freedesktop.portal.Desktop", Gio.BusNameOwnerFlags.NONE,
                 on_bus, lambda *_: (FOLDER / "ready").touch(), lambda *_: sys.exit("no bus, or the name is taken"))
GLib.MainLoop().run()
