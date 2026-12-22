#!/usr/bin/python3
# A test IBus engine for the private bus only. FAKE_MODE: what a reset does with the preedit.
#   none      nothing is committed (the preedit is dropped)
#   other     "アカサカ" is committed instead of the preedit
#   delay<ms> the preedit is committed <ms> later
# Keys: letters compose, Tab selects "赤坂", Return commits, Space without preedit commits
# U+3000 directly, "d" without preedit commits "赤坂" directly.
import os, sys, gi
gi.require_version('IBus', '1.0')
from gi.repository import IBus, GLib, GObject
MODE = os.environ['FAKE_MODE']

class Fake(IBus.Engine):
    __gtype_name__ = 'FakeEngine'
    def __init__(self, **kw):
        super().__init__(**kw); self.keys = ''; self.shown = ''
    def draw(self, text):
        self.shown = text
        self.update_preedit_text_with_mode(IBus.Text.new_from_string(text), len(text), bool(text), IBus.PreeditFocusMode.CLEAR)
    def commit(self, text):
        print('FAKE commit', text, flush=True)
        self.commit_text(IBus.Text.new_from_string(text))
    def do_process_key_event(self, keyval, keycode, state):
        if state & (IBus.ModifierType.RELEASE_MASK | IBus.ModifierType.CONTROL_MASK): return False
        name = IBus.keyval_name(keyval)
        if name == 'd' and not self.shown: self.commit('赤坂'); return True
        if len(name) == 1 and name.isalpha():
            self.keys += name
            self.draw({'akasaka': 'あかさか', 'x': 'ｘ'}.get(self.keys, self.keys)); return True
        if name == 'Tab' and self.shown: self.draw('赤坂'); return True
        if name == 'Return' and self.shown:
            text = self.shown; self.keys = ''; self.draw(''); self.commit(text); return True
        if name == 'space' and not self.shown: self.commit('\u3000'); return True
        return False
    def do_reset(self):
        text = self.shown; self.keys = ''
        print('FAKE reset', repr(text), flush=True)
        if not text: return
        self.draw('')
        if MODE == 'other': self.commit('アカサカ')
        elif MODE.startswith('delay'):
            GLib.timeout_add(int(MODE[5:]), lambda: self.commit(text) and False)

IBus.init()
bus = IBus.Bus(); loop = GLib.MainLoop()
factory = IBus.Factory.new(bus.get_connection())
factory.add_engine('fake', GObject.type_from_name('FakeEngine'))
c = IBus.Component.new('org.test.Fake', 'fake', '1', 'x', 'x', 'x', '', 'x')
c.add_engine(IBus.EngineDesc.new('fake', 'fake', 'fake', 'ja', 'x', 'x', '', 'us'))
bus.register_component(c); bus.request_name('org.test.Fake', 0)
print('FAKE ready', MODE, flush=True); loop.run()
