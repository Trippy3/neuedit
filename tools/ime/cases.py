"""The IME cases: what is done and what the files must hold afterwards.

Every case first types the reading あかさか at the start of sample.txt with the input
method on, then takes its steps, then saves every document.

Steps: an X key name or combination (`Control_L+z`); `@SPOT` clicks (`@other:SPOT` in the
other window); `~SECONDS` waits; `!STOP`, `!CONT` and `!KILL` signal the XIM server of the
case's own session; `!open:NAME` runs `neuedit NAME.txt` as another process, without waiting for
it; `!close` asks the window to close, as its close button does; `!focus:NAME` moves the
focus to that file's window; `!undoN` saves and notes the text. For a tab being moved:
`!tonew` moves the focus to the new window and `!away` to no window; `!stopapp` and
`!contapp` stop the app and let it go on. `!outside:TEXT` writes sample.txt as another
program does. `!disk:NAME=TEXT` checks what the file holds now, before the last saves.
"""

W, V, L = "赤坂", "赤坂駅", "赤坂見附駅"
READ = "a k a s a k a"
SAMPLE, OTHER, THIRD = "sample.txt", "other.txt", "third.txt"


class Case:
    def __init__(self, steps, want, doc="ABCDE", im="mozc", layout="one", moves=True, focuses=True):
        self.steps, self.want, self.doc, self.im, self.layout = steps, want, doc, im, layout
        self.moves = moves  # `detach`: whether the tab gets its window
        self.focuses = focuses  # `detach`: whether the window manager gives that window the focus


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
    # The settings are shown and closed: the word stays, and typing goes on in the document.
    "settings": one("Tab @end Control_L+comma ~.6 Control_L+w ~.6 x Return", W + "ABCDEｘ"),
    "settingstype": one("Tab @end Control_L+comma ~.6 d Return Control_L+w ~.6 x Return", W + "ABCDEｘ"),
    # The same with an untitled document, which is empty, or gets a word that is dropped.
    "newfile": one("Tab @end Control_L+n ~.6 Control_L+w ~.6 x Return", W + "ABCDEｘ"),
    "newfiletype": one("Tab @end Control_L+n ~.6 d Return Control_L+w ~.6 Tab Tab Return ~.6 x Return",
                       W + "ABCDEｘ"),
}

# F10 is the input method's while it composes (Mozc makes half-width letters), and opens the
# menu otherwise. With the mouse the menu opens at any time, and the word is not lost.
MENU = {
    "f10": one("F10 Return", "akasakaABCDE"),
    "tabf10": one("Tab F10 Return x Return", "akasakaｘABCDE"),
    "f10after": one("Tab Return F10 ~.3 Escape ~.2 x Return", W + "ｘABCDE"),
    "menuclick": one("Tab @menu ~.3 Escape ~.2 x Return", W + "ｘABCDE"),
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

# The same, with the other tab shown by a file another `neuedit` hands over (single instance).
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
    # The focus moves while the input method has keys of the composition: they stay in it.
    "wintyping": windows("Tab Return a i u e o !focus:other ~.4 x Return", W + "あいうえおABCDE", "ｘSECOND"),
    "winopen": windows("Tab !open:other ~.6", W + "ABCDE"),
    "winopenq": windows(_Q + "Delete !open:other !CONT ~.6", W + "ABCDE"),
}

# The tab moves into a window of its own (Control+Shift+N) with keys still on their way; needs
# a window manager, which gives the new window the focus. While text is being composed the tab
# stays: a key the input method takes up (`charq`, `fchar`) starts that.
_NEW = "Control_L+Shift_L+n"
_OFF = "Tab Return Zenkaku_Hankaku ~.3"


def detach(steps, sample, **more):
    return Case(steps, {SAMPLE: sample, OTHER: "SECOND"}, layout="detach", **more)


DETACH = {
    "d-plain": detach(f"Tab Return ~.2 {_NEW} ~1 x Return", W + "ｘABCDE"),
    "d-left": detach(f"Tab @end {_NEW} ~1 x Return", W + "ABCDEｘ"),
    **{f"d-{name}": detach(f"{keys} {_NEW} !CONT ~1.2", soon)
       for name, (keys, soon, _) in _KEYS.items() if "char" not in name},
    **{f"d-{name}L": detach(f"{keys} {_NEW} ~1.2 !CONT ~1.2", late or soon)
       for name, (keys, soon, late) in _KEYS.items() if name != "fchar"},
    "d-charq": detach(f"{_Q}x {_NEW} !CONT ~1.2 Return ~.3", W + "ABCDEｘ", moves=False),
    "d-fchar": detach(f"{_F}x {_NEW} !CONT ~1.2 Return ~.3", "ｘ" + W + "ABCDE", moves=False),
    "d-fcharL": detach(f"{_F}x {_NEW} ~1.2 !CONT ~1.2 Return ~.3", "ｘ" + W + "ABCDE", moves=False),
    # Typed while the window is being made, and as it gets the keyboard: all in the document
    # that moves, in order, and nothing in the one left behind.
    "d-during": detach(f"Tab Return ~.2 {_NEW} a i u e o a i u e o ~.8 Zenkaku_Hankaku ~.4",
                       W + "あいうえおあいうえおABCDE"),
    "d-offduring": detach(f"{_OFF} {_NEW} a i u e o a i u e o ~1.2", W + "aiueoaiueoABCDE"),
}

# One key so many milliseconds after Control+Shift+N, and one when the move is long over: the
# caret must have gone along, also where the text around it does not tell where it was (an `a`
# typed before an `a`). To be run as `gap.b`.
GAP = {"g-close": detach(f"{_OFF} {_NEW} !close a ~1.2", W + "aABCDE")}
for _ms in (0, 10, 20, 30, 40, 50, 60, 80, 100, 150):
    _moving = f"{_OFF} {_NEW} ~{_ms / 1000}"
    GAP[f"g-type{_ms}"] = detach(f"{_moving} a ~.6 b ~.4", W + "ababc", doc="abc")
    GAP[f"g-bs{_ms}"] = detach(f"{_moving} a ~.6 BackSpace ~.4", W + "abc", doc="abc")
    GAP[f"g-mix{_ms}"] = detach(f"{_moving} a Left BackSpace b ~.6 c ~.4", "赤bcaabc", doc="abc")
    # The save in the middle is the document's, and saves what was typed before it.
    GAP[f"g-save{_ms}"] = detach(
        f"{_moving} x Control_L+s y ~.6 !disk:sample={W}xABCDE !disk:other=SECOND z ~.4", W + "xyzABCDE")

# The new window is not given the keyboard: the tab stays, and what is typed goes on into it,
# also past the end of the wait. To be run as `nofocus.b`.
_LONG = " ~.12 ".join("abcdefghijklmno")
_KANA = " ~.12 ".join("aiueoaiueoaiueo")


def nofocus(steps, sample, **more):
    return detach(steps, sample, **{"focuses": False, "moves": False, **more})


NOFOCUS = {
    "n-burst": nofocus(f"{_OFF} {_NEW} a b c ~1.6", W + "abcABCDE"),
    "n-slow": nofocus(f"{_OFF} {_NEW} {_LONG} ~.5", W + "abcdefghijklmnoABCDE"),
    "n-save": nofocus(
        f"{_OFF} {_NEW} {_LONG} Control_L+s ~.5 !disk:other=SECOND !disk:sample={W}abcdefghijklmnoABCDE",
        W + "abcdefghijklmnoABCDE"),
    # A composition goes on too.
    "n-kana": nofocus(f"Tab Return ~.2 {_NEW} {_KANA} ~.5 Return ~.3", W + "あいうえお" * 3 + "ABCDE"),
    "n-again": nofocus(f"{_OFF} {_NEW} a ~1.6 {_NEW} b ~1.6 c ~.3", W + "abcABCDE"),
    # The user is in another program when the wait ends.
    "n-away": nofocus(f"{_OFF} {_NEW} a ~.3 !away ~1.4", W + "aABCDE"),
    # The keyboard comes late, but it comes.
    "n-late": nofocus(f"{_OFF} {_NEW} a ~.5 !tonew b ~1.4 c ~.3", W + "abcABCDE", moves=True),
    # The app stands still for longer than the wait while it is given the keyboard.
    **{f"n-stall{ms}": nofocus(f"{_OFF} {_NEW} ~{ms / 1000} !stopapp a b ~1.6 !contapp ~1 c ~.3",
                               W + "abcABCDE", focuses=True, moves=True)
       for ms in (30, 60, 90, 120, 200)},
    # Another program changed the file, and it is asked about during the move. The question
    # opens on cancel; the second Tab comes to "overwrite".
    "n-ask": nofocus(
        f"{_OFF} !outside:EXTERNAL ~.25 {_NEW} ~.02 Control_L+s ~.8 Escape ~.2 x ~.3 !disk:sample=EXTERNAL "
        "Control_L+s ~.4 Tab ~.2 Tab ~.2 Return ~.4", W + "xABCDE", focuses=True),
}

GROUPS = {
    "same": SAME, "fake": FAKE, "stalled": STALL, "tabs": TABS, "held": HELD, "open": OPEN,
    "closing": CLOSE, "windows": WINDOWS, "detach": DETACH, "gap": GAP,
    "nofocus": NOFOCUS, "menu": MENU,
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
