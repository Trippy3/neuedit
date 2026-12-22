"""The IME cases: what is done and what the files must hold afterwards.

Every case first types the reading あかさか at the start of sample.txt with the input
method on, then takes its steps, then saves every document.

Steps: an X key name or combination (`Control_L+z`); `@SPOT` clicks (`@other:SPOT` in the
other window); `~SECONDS` waits; `!STOP`, `!CONT` and `!KILL` signal the XIM server of the
case's own session; `!open:NAME` runs `ne NAME.txt` as another process, without waiting for
it; `!close` asks the window to close, as its close button does; `!focus:NAME` moves the
focus to that file's window; `!undoN` saves and notes the text.
"""

W, V, L = "赤坂", "赤坂駅", "赤坂見附駅"
READ = "a k a s a k a"
SAMPLE, OTHER, THIRD = "sample.txt", "other.txt", "third.txt"


class Case:
    def __init__(self, steps, want, doc="ABCDE", im="mozc", layout="one"):
        self.steps, self.want, self.doc, self.im, self.layout = steps, want, doc, im, layout


def one(steps, want, **more):
    return Case(steps, {SAMPLE: want}, **more)


def tabs(steps, sample, other="SECOND", third=None, **more):
    want = {SAMPLE: sample, OTHER: other}
    if third is not None:
        want[THIRD] = third
    return Case(steps, want, layout="tabs", **more)


def windows(steps, sample, other="SECOND", **more):
    return Case(steps, {SAMPLE: sample, OTHER: other}, layout="windows", **more)


# One document: a click while composing leaves the text once, and what is typed next goes
# where the click was.
SAME = {
    "suggest": one("@end x Return", "あかさかABCDEｘ"),
    "tab": one("Tab @end x Return", W + "ABCDEｘ"),
    "tab3": one("Tab Tab Tab @end x Return", V + "ABCDEｘ"),
    "shifttab": one("Tab Tab Tab Shift_L+Tab @end x Return", L + "ABCDEｘ"),
    "space": one("space @end x Return", W + "ABCDEｘ"),
    "enter": one("Tab Return @end x Return", W + "ABCDEｘ"),
    "esc": one("Tab Escape @end x Return", "あかさかABCDEｘ"),
    "cancel": one("Escape Escape Escape @end x Return", "ABCDEｘ"),
    "again": one(f"Tab @end {READ} Tab Return", W + "ABCDE" + W),
    "again2": one(f"Tab @end {READ} Tab @start x Return", "ｘ" + W + "ABCDE" + W),
    "zenspace": one("Tab @end space x Return", W + "ABCDE\u3000ｘ"),
    "imeoff": one("Tab @end Zenkaku_Hankaku x", W + "ABCDEx"),
    "save": one("Tab @end Control_L+s", W + "ABCDE"),
    "mid": one("Tab @mid x Return", W + "ABCDｘE"),
    "inside": one("Tab @inside x Return", "赤ｘ坂ABCDE"),
    "line2": one("Tab @line2 x Return", W + "ABCDE\nFGHIJｘ", doc="ABCDE\nFGHIJ"),
    "shift": one("Tab @shiftend", W + "ABCDE"),
    "double": one("Tab @double", W + "ABCDE"),
    "drag": one("Tab @drag", W + "ABCDE"),
    # Checked by its notes: the marker goes first, and nothing of the word is left last.
    "undo": one(
        "Tab @end x Return ~.3 Control_L+z ~.2 !undo1 Control_L+z ~.2 !undo2 Control_L+z ~.2 !undo3",
        "ABCDE",
    ),
    "keys": one("Tab Return x Return", W + "ｘABCDE"),
    "keys2": one(f"space Return {READ} space Return", W + W + "ABCDE"),
    "mode": one("Tab @end Control_L+e ~.6 Control_L+e ~.6", W + "ABCDE"),
}

# Input methods that commit nothing on reset, another text, or late (fakeim.py).
FAKE = {
    "none": one("Tab @end x Return", W + "ABCDEｘ", im="none"),
    "nonesp": one("Tab @end space", W + "ABCDE\u3000", im="none"),
    "nonesame": one("Tab @end d", W + "ABCDE" + W, im="none"),
    "other": one("Tab @end x Return", "アカサカABCDEｘ", im="other"),
    "delay": one("Tab @end x Return", W + "ABCDEｘ", im="delay60"),
    # Known to fail: the commit comes after 600 ms, and IBus gives it to the new context.
    "delaylong": one("Tab @end x Return ~.7", W + "ABCDEｘ", im="delay600"),
    "late0": one("Tab !STOP @end ~.3 !CONT ~.5", "アカサカ赤坂ABCDE", doc="赤坂ABCDE", im="other"),
    "lateedit": one(
        "Tab !STOP @end Control_L+Home Delete Delete ~.9 !CONT ~.5", "赤坂ABCDE", doc="赤坂ABCDE", im="other"
    ),
    "latetype": one("Tab !STOP @end x ~.9 !CONT ~.5", W + "ABCDEx", im="other"),
    "latetab": tabs("Tab !STOP @tab2 ~.3 !CONT ~.5", W + "ABCDE", im="other"),
    "tabother": tabs("Tab !STOP @tab2 !CONT ~.3 x Return", W + "ABCDE", "ｘSECOND", im="other"),
    "closelate": tabs(
        "Tab !STOP @end Control_L+s ~.9 Control_L+w ~.4 !CONT ~.5", W + "ABCDE", im="other"
    ),
}

# The XIM server stops answering, and dies or goes on. A key that waited over 500 ms is typed
# as it is.
STALL = {
    "stall": one("Tab ~.3 !STOP @end x ~.2 !CONT ~.5 y Return ~.3", W + "ABCDEｘｙ"),
    "resume": one("Tab ~.3 !STOP @end x ~1 !CONT ~.5 y Return ~.3", W + "ABCDExｙ"),
    "dead": one("Tab ~.3 !STOP @end x ~1 !KILL ~.3 a b c ~.5", W + "ABCDExabc"),
}

# Two documents in one window: another tab is clicked, or selected with a key.
TABS = {
    "tabclick": tabs("Tab @tab2 ~.3 x Return", W + "ABCDE", "ｘSECOND"),
    "tabback": tabs("Tab @tab2 @tab1 ~.3 @end x Return", W + "ABCDEｘ"),
    "tabkey": tabs("Tab @end Control_L+Next ~.3 x Return", W + "ABCDE", "ｘSECOND"),
    "tabsame": tabs(f"Tab @tab2 ~.3 {READ} Tab Return", W + "ABCDE", W + "SECOND"),
    "close": tabs("Tab @end Control_L+s ~.2 Control_L+w ~.4 x Return", W + "ABCDE", "ｘSECOND"),
    "closenow": tabs("Tab @end Control_L+s Control_L+w ~.4 x Return", W + "ABCDE", "ｘSECOND"),
}

# Keys typed in one tab while the input method does not answer, and then something that shows
# another tab. The server goes on at once or, in the cases ending in L, after the client has
# stopped waiting for it. `q`: the keys wait for an input context. `f`: they were sent.
_Q, _F = "Tab !STOP @end ", "Tab Return ~.2 Control_L+Home ~.2 !STOP "
_KEYS = {
    "delq": (_Q + "Delete", W + "ABCDE", None),
    "bsq": (_Q + "BackSpace", W + "ABCD", None),
    "charq": (_Q + "x", W + "ABCDEｘ", W + "ABCDEx"),
    "cutq": (_Q + "Shift_L+Left Shift_L+Left Control_L+x", W + "ABC", None),
    "undoq": (_Q + "Control_L+z", "ABCDE", None),
    "fdel": (_F + "Delete", "坂ABCDE", None),
    "fbs": ("Tab Return ~.2 !STOP BackSpace", "赤ABCDE", None),
    "fcut": (_F + "Shift_L+Right Control_L+x", "坂ABCDE", None),
    "fundo": (_F + "Control_L+z", "ABCDE", None),
    "fchar": (_F + "x", "ｘ" + W + "ABCDE", "x" + W + "ABCDE"),
}


def _held(prefix, switch, **want):
    cases = {}
    for name, (keys, soon, late) in _KEYS.items():
        cases[prefix + name] = tabs(f"{keys} {switch} !CONT ~.6", soon, **want)
        cases[prefix + name + "L"] = tabs(f"{keys} {switch} ~1.2 !CONT ~.6", late or soon, **want)
    cases[prefix + "fdellate"] = tabs(f"{_F}Delete ~.8 {switch} ~.4 !CONT ~.6", "坂ABCDE", **want)
    cases[prefix + "killq"] = tabs(f"{_Q}Delete {switch} !KILL ~1", W + "ABCDE", **want)
    return cases


HELD = {
    **_held("", "@tab2"),
    "closeq": tabs("Tab !STOP @start Delete Control_L+s @close1 !CONT ~.6", "坂ABCDE"),
    "closeqL": tabs("Tab !STOP @start Delete Control_L+s @close1 ~.8 !CONT ~.6", "坂ABCDE"),
    # What is typed after the click goes on after it.
    "thenq": tabs(_Q + "Delete @tab2 x !CONT ~.6 Return", W + "ABCDE", "ｘSECOND"),
    "thenqL": tabs(_Q + "Delete @tab2 x ~.8 !CONT ~.6", W + "ABCDE", "xSECOND"),
}

# The same, with the other tab shown by a file another `ne` hands over (single instance).
OPEN = {
    **_held("o-", "!open:other"),
    "o-thenq": tabs(_Q + "Delete !open:other x !CONT ~.6 Return", W + "ABCDE", "ｘSECOND"),
    # A file not open yet becomes a new tab.
    "o-new": tabs(_Q + "Delete !open:third !CONT ~.6", W + "ABCDE", third="THIRD"),
    "o-newL": tabs(_Q + "Delete !open:third ~1.2 !CONT ~.6", W + "ABCDE", third="THIRD"),
    "o-fnew": tabs(_F + "Delete !open:third !CONT ~.6", "坂ABCDE", third="THIRD"),
    # While composing, the text shown stays in its document, as when a tab is clicked.
    "o-comp": tabs("Tab !open:other ~.5 x Return", W + "ABCDE", "ｘSECOND"),
    "o-read": tabs("!open:other ~.5 x Return", "あかさかABCDE", "ｘSECOND"),
    "o-compnew": tabs("Tab !open:third ~.5 x Return", W + "ABCDE", third="ｘTHIRD"),
    "o-compL": tabs("Tab !STOP !open:other ~1.2 !CONT ~.6", W + "ABCDE"),
    "o-compother": tabs("Tab !STOP !open:other ~.3 !CONT ~.6", W + "ABCDE", im="other"),
    # The file shown already is asked for: the composition goes on.
    "o-same": tabs("Tab !open:sample ~.5 Return x Return", W + "ｘABCDE"),
    "o-back": tabs(
        "Tab !open:other ~.4 !open:sample ~.4 @end x Return", W + "ABCDEｘ"
    ),
}

# The window's close button overtakes no key either: the edit is asked about, and Return saves.
CLOSE = {
    "wmq": one("Tab Return ~.2 Control_L+s ~.2 Control_L+Home ~.2 !STOP Delete !close !CONT ~.5 Return ~.4", "坂ABCDE"),
    "wmqL": one("Tab Return ~.2 Control_L+s ~.2 Control_L+Home ~.2 !STOP Delete !close ~1.2 !CONT ~.5 Return ~.4", "坂ABCDE"),
    "wmcomp": one("Tab !close ~.5 Return ~.4", W + "ABCDE"),
}

# Two windows; needs a window manager (NE_TEST_WM).
WINDOWS = {
    "winclick": windows("Tab @other:far ~.3 x Return", W + "ABCDE", "SECONDｘ"),
    "winfast": windows("Tab @other:far x Return", W + "ABCDE", "SECONDｘ"),
    "winleft": windows("Tab @end @other:far x Return", W + "ABCDE", "SECONDｘ"),
    "winkey": windows("Tab !focus:other ~.3 x Return", W + "ABCDE", "ｘSECOND"),
    "winaway": windows("Tab !focus:other ~.3 !focus:sample ~.3 @end x Return", W + "ABCDEｘ"),
    "winback": windows("Tab @other:far @end x Return", W + "ABCDEｘ"),
    "winsame": windows(f"Tab @end @other:far {READ} Tab Return", W + "ABCDE", "SECOND" + W),
    "winnone": windows("Tab !focus:other ~.3 x Return", W + "ABCDE", "ｘSECOND", im="none"),
    "winstop": windows("Tab !STOP @end @other:far ~.1 !CONT ~.4 x Return", W + "ABCDE", "SECONDｘ"),
    "winhold": windows("Tab !STOP @end @other:far x !CONT ~.4 Return", W + "ABCDE", "SECONDｘ"),
    "winlate": windows("Tab !STOP @end @other:far ~.1 !CONT ~.5", "アカサカABCDE", im="other"),
    "winopen": windows("Tab !open:other ~.6", W + "ABCDE"),
    "winopenq": windows(_Q + "Delete !open:other !CONT ~.6", W + "ABCDE"),
}

GROUPS = {
    "same": SAME, "fake": FAKE, "stalled": STALL, "tabs": TABS, "held": HELD, "open": OPEN,
    "closing": CLOSE, "windows": WINDOWS,
}
CASES = {name: case for group in GROUPS.values() for name, case in group.items()}
assert not GROUPS.keys() & CASES.keys(), "a group is named like a case"
assert len(CASES) == sum(map(len, GROUPS.values())), "a case name is used twice"

# Runs that may fail, and the text sample.txt then holds; anything else is a failure. The
# fake input method holds its commit back on purpose; and about half the time, for keys sent
# without any pause, IBus returns the second Escape before it clears the reading.
KNOWN = {
    "delaylong.s": W + "ABCDEｘ" + W,
    "delaylong.b": W + "ABCDEｘ" + W,
    "delay.b": W + "ABCDEｘ" + W,
    "cancel.b": "あかさかABCDEｘ",
}
