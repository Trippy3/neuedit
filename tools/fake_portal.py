"""A stand-in for the desktop's file dialog (org.freedesktop.portal.FileChooser), for smoke.py.

    /usr/bin/python3 -I tools/fake_portal.py FOLDER

Runs on the bus of DBUS_SESSION_BUS_ADDRESS. FOLDER/asked gets a line for each dialog
asked for, with the window it is for; for one to save, also the name and the folder offered,
after tabs. The dialog stays open until FOLDER/answer is there:
the files chosen, a line each (one, to save), or empty for "cancelled". `!fail` in FOLDER/mode makes the
next request fail instead.

It also says whether the desktop is dark (org.freedesktop.portal.Settings), if FOLDER/scheme
is there: 1 for dark, 2 for light. A change of that file is told.
"""
import sys
from pathlib import Path

from gi.repository import Gio, GLib

FOLDER = Path(sys.argv[1])
XML = """<node><interface name="org.freedesktop.portal.FileChooser">
<method name="OpenFile"><arg type="s" direction="in"/><arg type="s" direction="in"/>
<arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
<method name="SaveFile"><arg type="s" direction="in"/><arg type="s" direction="in"/>
<arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
<property name="version" type="u" access="read"/></interface>
<interface name="org.freedesktop.portal.Settings">
<method name="Read"><arg type="s" direction="in"/><arg type="s" direction="in"/>
<arg type="v" direction="out"/></method>
<signal name="SettingChanged"><arg type="s"/><arg type="s"/><arg type="v"/></signal>
<property name="version" type="u" access="read"/></interface></node>"""
SCHEME = ("org.freedesktop.appearance", "color-scheme")


def asked(connection, sender, _path, _interface, method, parameters, invocation):
    parent, title, options = parameters.unpack()
    mode = FOLDER / "mode"
    with open(FOLDER / "asked", "a") as log:
        folder = bytes(options.get("current_folder", b"")).rstrip(b"\0").decode()
        offered = f"\t{options.get('current_name', '')}\t{folder}" if method == "SaveFile" else ""
        log.write(f"{parent} {title}{offered}\n")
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


def scheme():
    file = FOLDER / "scheme"
    text = file.read_text().strip() if file.exists() else ""
    return GLib.Variant("u", int(text)) if text else None


def read(_connection, _sender, _path, _interface, _method, parameters, invocation):
    value = scheme() if parameters.unpack() == SCHEME else None
    if value is None:
        invocation.return_dbus_error("org.freedesktop.portal.Error.NotFound", "no such setting")
    else:
        invocation.return_value(GLib.Variant("(v)", (GLib.Variant("v", value),)))


def tell_changes(connection, before):
    now = scheme()
    if now is not None and (before is None or now.unpack() != before.unpack()):
        connection.emit_signal(None, "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Settings",
                               "SettingChanged", GLib.Variant("(ssv)", (*SCHEME, now)))
    GLib.timeout_add(50, tell_changes, connection, now)
    return False


def on_bus(connection, _name):
    files, settings = Gio.DBusNodeInfo.new_for_xml(XML).interfaces
    for interface, answers in ((files, asked), (settings, read)):
        connection.register_object("/org/freedesktop/portal/desktop", interface, answers,
                                   lambda *_: GLib.Variant("u", 3), None)
    tell_changes(connection, scheme())


Gio.bus_own_name(Gio.BusType.SESSION, "org.freedesktop.portal.Desktop", Gio.BusNameOwnerFlags.NONE,
                 on_bus, lambda *_: (FOLDER / "ready").touch(), lambda *_: sys.exit("no bus, or the name is taken"))
GLib.MainLoop().run()
