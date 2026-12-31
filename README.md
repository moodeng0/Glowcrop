<div align="center">

<img src="assets/logo.png" width="96" alt="Glowcrop logo">

# Glowcrop

**Screenshots, but glass.**

<img src="https://img.shields.io/badge/Windows-11-0078D6" alt="Windows 11">
<img src="https://img.shields.io/badge/made_with-Rust-B7410E" alt="Made with Rust">
<img src="https://img.shields.io/badge/license-GPL--3.0-2E7D32" alt="GPL-3.0 license">

**[Download](https://github.com/moodeng0/Glowcrop/releases/latest)** |
[Report a bug](https://github.com/moodeng0/Glowcrop/issues/new)

<img src="docs/glowcrop.png" alt="A screenshot being taken with Glowcrop: a glowing frame around a trip plan, with a box, an arrow, two numbers and a hidden door code drawn on it, and two dark glass bars with the tools">

</div>

## What is Glowcrop?

Glowcrop takes screenshots. Press **Print Screen**, drag over the part you want, draw on it if you like, and press Enter to copy it.

It's one small file of less than 2 MB. There are no ads, no tracking and nothing to sign up for.

## Features

- **Four ways to capture.** Any area, one window, a whole screen, or a shape you draw yourself.
- **Draw on it.** Pen, marker, line, arrow, box, circle, text and numbers, in any color and thickness.
- **Hide what's private.** Drag over a name or a code and it turns into big squares. The real text isn't in the picture anymore.
- **Copy text from pictures.** Glowcrop reads the words in a screenshot and copies them, without the internet.
- **Magnifier.** See every pixel, and press C to copy the color under the mouse.
- **Change your mind.** Move or resize the area, and undo or redo anything you drew.
- **Wait first.** 3, 5 or 10 seconds, enough to open a menu.
- **Your recent screenshots.** Look at them right in Glowcrop, zoom in, and copy or delete them.
- **Any shortcut you like.** Even keys that Windows or another app already uses. Glowcrop takes them over while it's running.
- **PNG or JPG**, in any folder.
- **Stays out of the way.** It can start with Windows and sit in the tray.

## Keys

| Keys | What they do |
| --- | --- |
| Print Screen | Take a screenshot |
| Shift + Print Screen | Copy the whole screen right away |
| Enter or Ctrl + C | Copy |
| Hold Ctrl while you drag | Copy as soon as you let go |
| Ctrl + S | Save and copy |
| Ctrl + Shift + S | Save as… |
| Ctrl + T | Copy the text in it |
| Ctrl + Z, Ctrl + Y | Undo, redo |
| Ctrl + A | Pick the whole screen |
| Arrow keys | Move the area by one pixel, or resize it with Shift |
| Shift while you draw | Straight lines, squares and round circles |
| P, M, L, A, B, O, T, N, H | Pen, marker, line, arrow, box, circle, text, numbers, hide |
| Esc | Close |

## Install

You need Windows 11 (64-bit).

1. Download **GlowcropSetup.exe** from the [latest release](https://github.com/moodeng0/Glowcrop/releases/latest) and open it.
2. Click **Install**.

If Print Screen opens Snipping Tool too, turn off **Use the Print screen key to open screen capture** in Windows **Settings > Accessibility > Keyboard**.

> [!NOTE]
> Windows may say "Windows protected your PC". That's because Glowcrop isn't signed with a paid certificate. If you downloaded it from this page, click **More info**, then **Run anyway**.

To remove it, go to Windows **Settings > Apps**. Your screenshots stay in their folder.

Glowcrop is new and has only been tested on one PC so far. If something acts up, please [report it](https://github.com/moodeng0/Glowcrop/issues/new) and say which version of Windows you have.

## Privacy

Glowcrop goes online for one thing: once an hour it asks GitHub if there's a newer version, and it downloads that if you say yes or picked **Automatic**. The question says nothing about you or your PC, but like any website, GitHub can see your IP address. You can switch it off in the settings, under **New versions**.

Your screenshots stay on your PC, in `Pictures\Glowcrop` unless you pick another folder. If you don't want it to save the ones you copy, turn off **Save the ones I copy too**.

If you pick a shortcut that Windows or another app already uses, Glowcrop has to check every key you press to catch it. It only compares them with your shortcut. Nothing is kept or sent. With a free shortcut it only does this for a moment, while you're picking new keys in its window. The code is in [src/hook.rs](src/hook.rs).

## Build from source

You need Windows 11 and [Rust](https://rustup.rs).

```powershell
.\build.ps1            # make Release\GlowcropSetup.exe
cargo run --release    # start the app without installing it
cargo test
```

If Glowcrop is already running, exit it from the tray first.

## License

Glowcrop is free software under the [GPL-3.0 license](LICENSE). You can use, change and share it. If you share your own version, share its code under the same license.

Glowcrop isn't affiliated with Microsoft or Lightshot.
