//! Keys that take a screenshot, wherever you are.

use serde::{Deserialize, Serialize};
use windows::Win32::{
    Foundation::HWND,
    UI::Input::KeyboardAndMouse::*,
};

pub const ALT: u8 = 1;
const CONTROL: u8 = 2;
const SHIFT: u8 = 4;
pub const WINDOWS_KEY: u8 = 8;

const PRINT_SCREEN: u16 = VK_SNAPSHOT.0;

/// A key and what's held down with it. Key 0 means there's no shortcut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Shortcut {
    pub key: u16,
    pub with: u8,
}

/// Alt, Control, Shift and the Windows key, if they were down when this window got its last message.
pub fn held() -> u8 {
    held_with(|key| unsafe { GetKeyState(key.0 as i32) } < 0)
}

/// The same, but at this very moment.
pub fn held_now() -> u8 {
    held_with(is_down_now)
}

fn is_down_now(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(key.0 as i32) < 0 }
}

fn held_with(is_down: impl Fn(VIRTUAL_KEY) -> bool) -> u8 {
    let mut with = 0;
    for (part, down) in [(ALT, is_down(VK_MENU)), (CONTROL, is_down(VK_CONTROL)), (SHIFT, is_down(VK_SHIFT)), (WINDOWS_KEY, is_down(VK_LWIN) || is_down(VK_RWIN))] {
        if down {
            with |= part;
        }
    }
    with
}

impl Shortcut {
    pub const PRINT_SCREEN: Self = Self { key: PRINT_SCREEN, with: 0 };
    pub const WHOLE_SCREEN: Self = Self { key: PRINT_SCREEN, with: SHIFT };
    pub const NONE: Self = Self { key: 0, with: 0 };

    pub fn is_none(&self) -> bool {
        self.key == 0
    }

    pub fn is_print_screen(&self) -> bool {
        self.key == PRINT_SCREEN
    }

    /// Only Alt, Control, Shift or the Windows key so far, so there's more to come.
    pub fn is_unfinished(key: u16) -> bool {
        [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN, VK_LSHIFT, VK_RSHIFT, VK_LCONTROL, VK_RCONTROL, VK_LMENU, VK_RMENU].iter().any(|k| k.0 == key)
    }

    /// Some programs press keys that aren't on any keyboard, to type letters or to remap other keys.
    pub fn is_real(key: u16) -> bool {
        !matches!(key, 0 | 0xE7 | 0xE8 | 0xFF)
    }

    /// Windows locks the PC with Win + L, and never lets another program have it.
    pub fn is_impossible(&self) -> bool {
        self.key == b'L' as u16 && self.with == WINDOWS_KEY
    }

    /// You'd miss this key while Glowcrop is running, because it's for typing or moving around.
    pub fn is_for_typing(&self) -> bool {
        let is_special = self.is_print_screen() || [VK_PAUSE, VK_SCROLL, VK_CAPITAL, VK_NUMLOCK].iter().any(|k| k.0 == self.key) || (VK_F1.0..=VK_F24.0).contains(&self.key) || (VK_BROWSER_BACK.0..=VK_LAUNCH_APP2.0).contains(&self.key);
        !self.is_none() && !is_special && self.with & (ALT | CONTROL | WINDOWS_KEY) == 0
    }

    pub fn is_down(&self) -> bool {
        !self.is_none() && is_down_now(VIRTUAL_KEY(self.key))
    }

    pub fn name(&self) -> String {
        if self.is_none() {
            return "None".into();
        }
        let mut words: Vec<String> = [(CONTROL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift"), (WINDOWS_KEY, "Win")].iter().filter(|(part, _)| self.with & part != 0).map(|(_, name)| name.to_string()).collect();
        words.push(match VIRTUAL_KEY(self.key) {
            VK_SNAPSHOT => "Print Screen".into(),
            VK_PAUSE => "Pause".into(),
            VK_VOLUME_MUTE => "Mute".into(),
            VK_VOLUME_DOWN => "Volume Down".into(),
            VK_VOLUME_UP => "Volume Up".into(),
            VK_MEDIA_NEXT_TRACK => "Next Track".into(),
            VK_MEDIA_PREV_TRACK => "Previous Track".into(),
            VK_MEDIA_STOP => "Stop".into(),
            VK_MEDIA_PLAY_PAUSE => "Play".into(),
            key @ VIRTUAL_KEY(0x70..=0x87) => format!("F{}", key.0 - 0x6F),
            key => name_of(key.0),
        });
        words.join(" + ")
    }

    /// From now on, Windows tells this window when the keys are pressed. False if Windows or another program keeps
    /// them. Then there's only the hard way, see hook.rs.
    pub fn listen(&self, window: HWND, number: i32) -> bool {
        // Windows does something of its own with these, even if it says we can have them.
        if self.with & WINDOWS_KEY != 0 || [VK_CAPITAL, VK_NUMLOCK, VK_SCROLL].iter().any(|k| k.0 == self.key) {
            return false;
        }
        let with = HOT_KEY_MODIFIERS(self.with as u32) | MOD_NOREPEAT;
        unsafe { RegisterHotKey(Some(window), number, with, self.key as u32).is_ok() }
    }

    pub fn stop(window: HWND, number: i32) {
        unsafe { _ = UnregisterHotKey(Some(window), number) };
    }
}

/// What's written on a key, on the keyboard you have.
fn name_of(key: u16) -> String {
    let is_far = [VK_INSERT, VK_DELETE, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_DIVIDE, VK_NUMLOCK, VK_APPS].iter().any(|k| k.0 == key);
    let mut text = [0u16; 40];
    let length = unsafe {
        let place = MapVirtualKeyW(key as u32, MAPVK_VK_TO_VSC);
        GetKeyNameTextW((place << 16 | (is_far as u32) << 24) as i32, &mut text)
    };
    match length {
        ..=0 => format!("Key {key}"),
        _ => String::from_utf16_lossy(&text[..length as usize]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_keys_the_usual_way() {
        assert_eq!(Shortcut::PRINT_SCREEN.name(), "Print Screen");
        assert_eq!(Shortcut::WHOLE_SCREEN.name(), "Shift + Print Screen");
        assert_eq!(Shortcut { key: b'S' as u16, with: CONTROL | SHIFT }.name(), "Ctrl + Shift + S");
        assert_eq!(Shortcut { key: VK_F9.0, with: 0 }.name(), "F9");
        assert_eq!(Shortcut::NONE.name(), "None");
    }

    #[test]
    fn knows_which_keys_you_would_miss() {
        assert!(!Shortcut::PRINT_SCREEN.is_for_typing());
        assert!(Shortcut { key: b'S' as u16, with: SHIFT }.is_for_typing());
        assert!(!Shortcut { key: b'S' as u16, with: ALT }.is_for_typing());
        assert!(!Shortcut::NONE.is_for_typing());
        assert!(Shortcut { key: b'L' as u16, with: WINDOWS_KEY }.is_impossible());
        assert!(Shortcut::is_unfinished(VK_SHIFT.0));
    }
}
