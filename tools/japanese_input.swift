// Turn on macOS's own Japanese input, and use it: for GitHub's Macs, which have none on. It
// changes the settings of whoever runs it.
//
//     swift tools/japanese_input.swift
import Carbon
import Foundation

let method = "com.apple.inputmethod.Kotoeri.RomajiTyping"

func source(_ id: String) -> TISInputSource? {
    let wanted = [kTISPropertyInputSourceID as String: id] as CFDictionary
    return (TISCreateInputSourceList(wanted, true)?.takeRetainedValue() as? [TISInputSource])?.first
}

for id in [method, method + ".Japanese"] {
    guard let found = source(id) else {
        print("not there: \(id)")
        exit(1)
    }
    print("on: \(id): \(TISEnableInputSource(found))")
}
// It takes a moment until it can be chosen.
for _ in 0..<20 {
    if let japanese = source(method + ".Japanese"), TISSelectInputSource(japanese) == noErr {
        Thread.sleep(forTimeInterval: 1)
        let current = TISCopyCurrentKeyboardInputSource().takeRetainedValue()
        let id = Unmanaged<CFString>.fromOpaque(TISGetInputSourceProperty(current, kTISPropertyInputSourceID)).takeUnretainedValue()
        print("in use: \(id)")
        if id as String == method + ".Japanese" { exit(0) }
    }
    Thread.sleep(forTimeInterval: 0.5)
}
print("cannot be chosen")
exit(1)
