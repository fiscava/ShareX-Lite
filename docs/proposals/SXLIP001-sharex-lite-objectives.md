# SXLIP001: ShareX-Lite objectives

Status: Proposed, 15 December 2026

## Why

Nushydude said:

> btw what i really need is a sharex lite :D
> i take region captures, scrolling captures, video (both gif and mp4) and save to specified folder + copy to clipboard. i'm probably using 5% of the app

ShareX-Lite is that 5%. Strip out everything else and focus on the things that are wanted.

## Keep

- Region capture
- Scrolling capture
- Video recording, GIF and MP4
- Save to a specified folder
- Copy to clipboard
- S3 support
- img.fish upload

## Strip

Everything not needed for the above, including uploaders other than S3 and img.fish, OCR, background remover, photo editor, image effects, tools, updater, and history, subject to dependency analysis. A crate is only removed once nothing kept depends on it, or that dependency is cut first.

## Approach

1. Map dependencies from the kept features down through the workspace crates.
2. Remove leaf crates first, building after each removal.
3. Remove UI surfaces, settings, hotkeys and localisation strings for removed features.
4. Keep the app building and the kept captures working at every step.

## Open questions

- Is OCR in scope?
- Which platforms must Lite ship on first?

## Hotkeys

Start with the bare minimum hotkey configuration: region capture, scrolling capture and screen recording only. No other default hotkeys.
