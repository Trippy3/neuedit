# Third-party material

What this repository contains that was not written for Neu Edit. Crates that Cargo
downloads are not listed here; `deny.toml` says which licenses they may have.

## gpui-fast-linux

- **Where:** `vendor/gpui-fast-linux`
- **From:** `gpui-fast-linux` 0.1.24 on crates.io, <https://github.com/longbridge/gpui-fast>
- **License:** Apache-2.0, Copyright 2022 - 2025 Zed Industries, Inc., Copyright 2026 Longbridge. The text is in `vendor/gpui-fast-linux/LICENSE`
- **Changes:** listed in `vendor/README.md`; each changed file says so at its top

## The name in the logo

- **Where:** `brand/logo-*.svg`, `brand/wordmark-*.svg`
- **From:** outlines of the letters of Sora, <https://github.com/sora-xor/sora-font>. The font itself is not included
- **License:** SIL Open Font License 1.1, Copyright 2019 The Sora Project Authors. The text is in `brand/Sora-OFL.txt`
- **Changes:** weight 590, with the space between the letters adjusted

## Solarized theme file

- **Where:** `crates/neuedit/assets/solarized.json`
- **From:** `themes/solarized.json` of GPUI Kit, <https://github.com/longbridge/gpui-kit>
- **License:** Apache-2.0, Copyright 2024 - 2026 Longbridge. The text is in `LICENSE`
- **Changes:** `tab_bar.segmented.background` is set in both themes; `muted.foreground` of Light is darker

The colors are the Solarized palette by Ethan Schoonover,
<https://github.com/altercation/solarized>, under the MIT License:

```text
Copyright (c) 2011 Ethan Schoonover

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.

```
