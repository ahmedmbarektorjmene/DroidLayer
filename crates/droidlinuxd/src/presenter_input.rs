#![allow(non_upper_case_globals)]

//! Wayland input translation helpers for the Android primary display.
//!
//! Translates the active host XKB keymap into genuine Android keycodes/meta
//! states where possible, falls back to ACTION_MULTIPLE text for characters not
//! representable by Android's Virtual.kcm, composes dead keys through
//! xkbcommon, and schedules host-side key repeat.

use std::collections::HashMap;
use std::env;
use std::ffi::OsStr;
use std::time::{Duration, Instant};
use xkbcommon::xkb;

pub const META_SHIFT_ON: i32 = 1;
pub const META_ALT_ON: i32 = 2;
pub const META_ALT_LEFT_ON: i32 = 16;
pub const META_SHIFT_LEFT_ON: i32 = 64;
pub const META_SHIFT_RIGHT_ON: i32 = 128;
pub const META_CTRL_ON: i32 = 4096;
pub const META_CTRL_LEFT_ON: i32 = 8192;
pub const META_META_ON: i32 = 65536;
pub const META_META_LEFT_ON: i32 = 131072;
pub const META_CAPS_LOCK_ON: i32 = 1048576;
pub const META_NUM_LOCK_ON: i32 = 2097152;
pub const META_SHIFT_MASK: i32 = META_SHIFT_ON | META_SHIFT_LEFT_ON | META_SHIFT_RIGHT_ON;

pub const KEYCODE_0: i32 = 7;
pub const KEYCODE_A: i32 = 29;
pub const KEYCODE_COMMA: i32 = 55;
pub const KEYCODE_PERIOD: i32 = 56;
pub const KEYCODE_ALT_LEFT: i32 = 57;
pub const KEYCODE_ALT_RIGHT: i32 = 58;
pub const KEYCODE_SHIFT_LEFT: i32 = 59;
pub const KEYCODE_SHIFT_RIGHT: i32 = 60;
pub const KEYCODE_TAB: i32 = 61;
pub const KEYCODE_SPACE: i32 = 62;
pub const KEYCODE_ENTER: i32 = 66;
pub const KEYCODE_BACK: i32 = 4;
pub const KEYCODE_DEL: i32 = 67;
pub const KEYCODE_GRAVE: i32 = 68;
pub const KEYCODE_MINUS: i32 = 69;
pub const KEYCODE_EQUALS: i32 = 70;
pub const KEYCODE_LEFT_BRACKET: i32 = 71;
pub const KEYCODE_RIGHT_BRACKET: i32 = 72;
pub const KEYCODE_BACKSLASH: i32 = 73;
pub const KEYCODE_SEMICOLON: i32 = 74;
pub const KEYCODE_APOSTROPHE: i32 = 75;
pub const KEYCODE_SLASH: i32 = 76;
pub const KEYCODE_MENU: i32 = 82;
pub const KEYCODE_PAGE_UP: i32 = 92;
pub const KEYCODE_PAGE_DOWN: i32 = 93;
pub const KEYCODE_FORWARD_DEL: i32 = 112;
pub const KEYCODE_CTRL_LEFT: i32 = 113;
pub const KEYCODE_CTRL_RIGHT: i32 = 114;
pub const KEYCODE_CAPS_LOCK: i32 = 115;
pub const KEYCODE_SCROLL_LOCK: i32 = 116;
pub const KEYCODE_META_LEFT: i32 = 117;
pub const KEYCODE_META_RIGHT: i32 = 118;
pub const KEYCODE_SYSRQ: i32 = 120;
pub const KEYCODE_BREAK: i32 = 121;
pub const KEYCODE_MOVE_HOME: i32 = 122;
pub const KEYCODE_MOVE_END: i32 = 123;
pub const KEYCODE_INSERT: i32 = 124;
pub const KEYCODE_F1: i32 = 131;
pub const KEYCODE_NUM_LOCK: i32 = 143;
pub const KEYCODE_NUMPAD_0: i32 = 144;
pub const KEYCODE_NUMPAD_DIVIDE: i32 = 154;
pub const KEYCODE_NUMPAD_MULTIPLY: i32 = 155;
pub const KEYCODE_NUMPAD_SUBTRACT: i32 = 156;
pub const KEYCODE_NUMPAD_ADD: i32 = 157;
pub const KEYCODE_NUMPAD_DOT: i32 = 158;
pub const KEYCODE_NUMPAD_COMMA: i32 = 159;
pub const KEYCODE_NUMPAD_ENTER: i32 = 160;
pub const KEYCODE_NUMPAD_EQUALS: i32 = 161;

pub const ACTION_DOWN: i32 = 0;
pub const ACTION_UP: i32 = 1;
pub const ACTION_MOVE: i32 = 2;
pub const ACTION_HOVER_MOVE: i32 = 7;
pub const ACTION_SCROLL: i32 = 8;
pub const ACTION_HOVER_ENTER: i32 = 9;
pub const ACTION_HOVER_EXIT: i32 = 10;
pub const ACTION_BUTTON_PRESS: i32 = 11;
pub const ACTION_BUTTON_RELEASE: i32 = 12;

pub const SOURCE_MOUSE: i32 = 8194;

/// Reverse mapping into Android's Virtual.kcm base/shift layout. Returns
/// (Android keycode, base_shift). Caps Lock adjustment is applied separately.
pub fn char_to_key(ch: char) -> Option<(i32, bool)> {
    let b = ch as u32;
    if ch.is_ascii_lowercase() {
        return Some((KEYCODE_A + (ch as u8 - b'a') as i32, false));
    }
    if ch.is_ascii_uppercase() {
        return Some((KEYCODE_A + (ch as u8 - b'A') as i32, true));
    }
    if ch.is_ascii_digit() {
        return Some((KEYCODE_0 + (ch as u8 - b'0') as i32, false));
    }
    let mapped = match ch {
        ' ' => (KEYCODE_SPACE, false),
        ',' => (KEYCODE_COMMA, false),
        '<' => (KEYCODE_COMMA, true),
        '.' => (KEYCODE_PERIOD, false),
        '>' => (KEYCODE_PERIOD, true),
        '/' => (KEYCODE_SLASH, false),
        '?' => (KEYCODE_SLASH, true),
        '`' => (KEYCODE_GRAVE, false),
        '~' => (KEYCODE_GRAVE, true),
        '-' => (KEYCODE_MINUS, false),
        '_' => (KEYCODE_MINUS, true),
        '=' => (KEYCODE_EQUALS, false),
        '+' => (KEYCODE_EQUALS, true),
        '[' => (KEYCODE_LEFT_BRACKET, false),
        '{' => (KEYCODE_LEFT_BRACKET, true),
        ']' => (KEYCODE_RIGHT_BRACKET, false),
        '}' => (KEYCODE_RIGHT_BRACKET, true),
        '\\' => (KEYCODE_BACKSLASH, false),
        '|' => (KEYCODE_BACKSLASH, true),
        ';' => (KEYCODE_SEMICOLON, false),
        ':' => (KEYCODE_SEMICOLON, true),
        '\'' => (KEYCODE_APOSTROPHE, false),
        '"' => (KEYCODE_APOSTROPHE, true),
        ')' => (KEYCODE_0 + 0, true),
        '!' => (KEYCODE_0 + 1, true),
        '@' => (KEYCODE_0 + 2, true),
        '#' => (KEYCODE_0 + 3, true),
        '$' => (KEYCODE_0 + 4, true),
        '%' => (KEYCODE_0 + 5, true),
        '^' => (KEYCODE_0 + 6, true),
        '&' => (KEYCODE_0 + 7, true),
        '*' => (KEYCODE_0 + 8, true),
        '(' => (KEYCODE_0 + 9, true),
        _ => {
            let _ = b;
            return None;
        }
    };
    Some(mapped)
}

fn meta_for_char(mut meta: i32, ch: char, caps_lock: bool) -> i32 {
    let Some((_, base_shift)) = char_to_key(ch) else {
        return meta;
    };
    let mut shift = base_shift;
    if ch.is_ascii_alphabetic() && caps_lock {
        shift = !shift;
    }
    meta &= !META_SHIFT_MASK;
    if shift {
        meta |= META_SHIFT_ON | META_SHIFT_LEFT_ON;
    }
    meta
}

pub fn special_keycode(sym: u32) -> Option<i32> {
    use xkb::keysyms::*;
    let code = match sym {
        KEY_Return => KEYCODE_ENTER,
        KEY_KP_Enter => KEYCODE_NUMPAD_ENTER,
        KEY_Tab | KEY_ISO_Left_Tab | KEY_KP_Tab => KEYCODE_TAB,
        KEY_BackSpace => KEYCODE_DEL,
        KEY_Delete => KEYCODE_FORWARD_DEL,
        KEY_Escape => KEYCODE_BACK,
        KEY_Insert | KEY_KP_Insert | KEY_KP_0 => KEYCODE_INSERT,
        KEY_Home | KEY_KP_Home => KEYCODE_MOVE_HOME,
        KEY_End | KEY_KP_End => KEYCODE_MOVE_END,
        KEY_Page_Up | KEY_KP_Page_Up => KEYCODE_PAGE_UP,
        KEY_Page_Down | KEY_KP_Page_Down => KEYCODE_PAGE_DOWN,
        KEY_Left | KEY_KP_Left => 21,
        KEY_Right | KEY_KP_Right => 22,
        KEY_Up | KEY_KP_Up => 19,
        KEY_Down | KEY_KP_Down => 20,
        KEY_Menu => KEYCODE_MENU,
        KEY_Print | KEY_Sys_Req => KEYCODE_SYSRQ,
        KEY_Pause => KEYCODE_BREAK,
        KEY_Break => KEYCODE_BREAK,
        KEY_Scroll_Lock => KEYCODE_SCROLL_LOCK,
        KEY_Num_Lock => KEYCODE_NUM_LOCK,
        KEY_Caps_Lock => KEYCODE_CAPS_LOCK,
        KEY_Shift_L => KEYCODE_SHIFT_LEFT,
        KEY_Shift_R => KEYCODE_SHIFT_RIGHT,
        KEY_Control_L => KEYCODE_CTRL_LEFT,
        KEY_Control_R => KEYCODE_CTRL_RIGHT,
        KEY_Alt_L => KEYCODE_ALT_LEFT,
        KEY_Alt_R => KEYCODE_ALT_RIGHT,
        KEY_Meta_L | KEY_Super_L | KEY_Hyper_L => KEYCODE_META_LEFT,
        KEY_Meta_R | KEY_Super_R => KEYCODE_META_RIGHT,
        KEY_F1 => KEYCODE_F1,
        KEY_F2 => KEYCODE_F1 + 1,
        KEY_F3 => KEYCODE_F1 + 2,
        KEY_F4 => KEYCODE_F1 + 3,
        KEY_F5 => KEYCODE_F1 + 4,
        KEY_F6 => KEYCODE_F1 + 5,
        KEY_F7 => KEYCODE_F1 + 6,
        KEY_F8 => KEYCODE_F1 + 7,
        KEY_F9 => KEYCODE_F1 + 8,
        KEY_F10 => KEYCODE_F1 + 9,
        KEY_F11 => KEYCODE_F1 + 10,
        KEY_F12 => KEYCODE_F1 + 11,
        KEY_KP_1 => KEYCODE_NUMPAD_0 + 1,
        KEY_KP_2 => KEYCODE_NUMPAD_0 + 2,
        KEY_KP_3 => KEYCODE_NUMPAD_0 + 3,
        KEY_KP_4 => KEYCODE_NUMPAD_0 + 4,
        KEY_KP_5 => KEYCODE_NUMPAD_0 + 5,
        KEY_KP_6 => KEYCODE_NUMPAD_0 + 6,
        KEY_KP_7 => KEYCODE_NUMPAD_0 + 7,
        KEY_KP_8 => KEYCODE_NUMPAD_0 + 8,
        KEY_KP_9 => KEYCODE_NUMPAD_0 + 9,
        KEY_KP_Decimal => KEYCODE_NUMPAD_DOT,
        KEY_KP_Separator => KEYCODE_NUMPAD_COMMA,
        KEY_KP_Add => KEYCODE_NUMPAD_ADD,
        KEY_KP_Subtract => KEYCODE_NUMPAD_SUBTRACT,
        KEY_KP_Multiply => KEYCODE_NUMPAD_MULTIPLY,
        KEY_KP_Divide => KEYCODE_NUMPAD_DIVIDE,
        KEY_KP_Equal => KEYCODE_NUMPAD_EQUALS,
        _ => return None,
    };
    Some(code)
}

fn is_modifier_keycode(code: i32) -> bool {
    matches!(
        code,
        KEYCODE_SHIFT_LEFT
            | KEYCODE_SHIFT_RIGHT
            | KEYCODE_CTRL_LEFT
            | KEYCODE_CTRL_RIGHT
            | KEYCODE_ALT_LEFT
            | KEYCODE_ALT_RIGHT
            | KEYCODE_META_LEFT
            | KEYCODE_META_RIGHT
            | KEYCODE_CAPS_LOCK
            | KEYCODE_NUM_LOCK
            | KEYCODE_SCROLL_LOCK
    )
}

fn compute_meta(state: &xkb::State) -> i32 {
    let active = |name: &str| state.mod_name_is_active(name, xkb::STATE_MODS_EFFECTIVE);
    let mut meta = 0;
    if active(xkb::MOD_NAME_SHIFT) {
        meta |= META_SHIFT_ON | META_SHIFT_LEFT_ON;
    }
    if active(xkb::MOD_NAME_CAPS) {
        meta |= META_CAPS_LOCK_ON;
    }
    if active(xkb::MOD_NAME_ALT) {
        meta |= META_ALT_ON | META_ALT_LEFT_ON;
    }
    if active(xkb::MOD_NAME_CTRL) {
        meta |= META_CTRL_ON | META_CTRL_LEFT_ON;
    }
    if active(xkb::MOD_NAME_LOGO) {
        meta |= META_META_ON | META_META_LEFT_ON;
    }
    if active(xkb::MOD_NAME_NUM) {
        meta |= META_NUM_LOCK_ON;
    }
    meta
}

pub fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

struct ActiveRepeat {
    wayland_key: u32,
    keycode: i32,
    meta: i32,
    count: i32,
    interval: Duration,
    next: Instant,
}

pub struct KeyTranslator {
    ctx: xkb::Context,
    keymap: Option<xkb::Keymap>,
    state: Option<xkb::State>,
    #[allow(dead_code)]
    compose_table: Option<xkb::compose::Table>,
    compose_state: Option<xkb::compose::State>,
    meta: i32,
    key_releases: HashMap<u32, Option<(i32, i32)>>,
    active_repeat: Option<ActiveRepeat>,
    repeat_rate: i32,
    repeat_delay_ms: u64,
}

impl KeyTranslator {
    pub fn new() -> Self {
        let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let locale_from_env = env::var("LC_ALL")
            .ok()
            .filter(|v| !v.is_empty())
            .or_else(|| env::var("LC_CTYPE").ok().filter(|v| !v.is_empty()))
            .or_else(|| env::var("LANG").ok().filter(|v| !v.is_empty()));
        let mut locales: Vec<String> = Vec::new();
        if let Some(locale) = locale_from_env {
            locales.push(locale);
        }
        for fallback in ["en_US.UTF-8", "C.UTF-8"] {
            if !locales.iter().any(|l| l == fallback) {
                locales.push(fallback.to_string());
            }
        }
        let mut compose_table = None;
        for locale in locales {
            if let Ok(table) = xkb::compose::Table::new_from_locale(
                &ctx,
                OsStr::new(&locale),
                xkb::compose::COMPILE_NO_FLAGS,
            ) {
                compose_table = Some(table);
                break;
            }
        }
        let compose_state = compose_table
            .as_ref()
            .map(|table| xkb::compose::State::new(table, xkb::compose::STATE_NO_FLAGS));
        Self {
            ctx,
            keymap: None,
            state: None,
            compose_table,
            compose_state,
            meta: 0,
            key_releases: HashMap::new(),
            active_repeat: None,
            repeat_rate: 25,
            repeat_delay_ms: 500,
        }
    }

    pub fn set_keymap(&mut self, text: &str) -> bool {
        let Some(keymap) = xkb::Keymap::new_from_string(
            &self.ctx,
            text.to_string(),
            xkb::KEYMAP_FORMAT_TEXT_V1,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        ) else {
            return false;
        };
        let state = xkb::State::new(&keymap);
        self.keymap = Some(keymap);
        self.state = Some(state);
        self.key_releases.clear();
        self.active_repeat = None;
        self.meta = 0;
        if let Some(compose) = self.compose_state.as_mut() {
            compose.reset();
        }
        true
    }

    pub fn set_modifiers(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        state.update_mask(depressed, latched, locked, 0, 0, group);
        self.meta = compute_meta(state);
    }

    pub fn set_repeat_info(&mut self, rate: i32, delay: i32) {
        self.repeat_rate = if rate > 0 { rate } else { 0 };
        self.repeat_delay_ms = if delay > 0 { delay as u64 } else { 500 };
    }

    pub fn meta(&self) -> i32 {
        self.meta
    }

    fn caps_lock_active(&self) -> bool {
        self.state.as_ref().is_some_and(|state| {
            state.mod_name_is_active(xkb::MOD_NAME_CAPS, xkb::STATE_MODS_EFFECTIVE)
        })
    }

    fn start_repeat(&mut self, wayland_key: u32, keycode: i32, meta: i32, now: Instant) {
        if self.repeat_rate <= 0 || is_modifier_keycode(keycode) {
            self.active_repeat = None;
            return;
        }
        let interval = Duration::from_secs_f64(1.0 / self.repeat_rate as f64);
        self.active_repeat = Some(ActiveRepeat {
            wayland_key,
            keycode,
            meta,
            count: 0,
            interval,
            next: now + Duration::from_millis(self.repeat_delay_ms),
        });
    }

    pub fn key_press(&mut self, wayland_key: u32, now: Instant) -> Option<String> {
        let xkb_code = xkb::Keycode::new(wayland_key + 8);
        let sym = {
            let state = self.state.as_ref()?;
            state.key_get_one_sym(xkb_code).raw()
        };
        let caps = self.caps_lock_active();
        let meta = self.meta;

        if let Some(code) = special_keycode(sym) {
            self.key_releases.insert(wayland_key, Some((code, meta)));
            self.start_repeat(wayland_key, code, meta, now);
            return Some(format!("K 0 {code} {meta} 0\n"));
        }

        let shortcut = meta & (META_CTRL_ON | META_ALT_ON | META_META_ON) != 0;
        if shortcut {
            let text = xkb::keysym_to_utf8(xkb::Keysym::new(sym));
            let mut chars = text.chars();
            if let (Some(ch), None) = (chars.next(), chars.next()) {
                if !ch.is_control() {
                    if let Some((code, _)) = char_to_key(ch) {
                        let meta2 = meta_for_char(meta, ch, caps);
                        self.key_releases.insert(wayland_key, Some((code, meta2)));
                        self.start_repeat(wayland_key, code, meta2, now);
                        return Some(format!("K 0 {code} {meta2} 0\n"));
                    }
                }
            }
        }

        let mut text: Option<String> = None;
        if let Some(compose) = self.compose_state.as_mut() {
            match compose.feed(xkb::Keysym::new(sym)) {
                xkb::compose::FeedResult::Ignored => {
                    if let Some(state) = self.state.as_ref() {
                        text = Some(state.key_get_utf8(xkb_code));
                    }
                }
                xkb::compose::FeedResult::Accepted => match compose.status() {
                    xkb::compose::Status::Composed => {
                        text = compose.utf8().or_else(|| {
                            self.state
                                .as_ref()
                                .map(|state| state.key_get_utf8(xkb_code))
                        });
                        compose.reset();
                    }
                    xkb::compose::Status::Nothing => {
                        text = self
                            .state
                            .as_ref()
                            .map(|state| state.key_get_utf8(xkb_code));
                        compose.reset();
                    }
                    xkb::compose::Status::Composing => {}
                    xkb::compose::Status::Cancelled => {
                        compose.reset();
                    }
                },
            }
        } else if let Some(state) = self.state.as_ref() {
            text = Some(state.key_get_utf8(xkb_code));
        }

        let Some(text) = text.filter(|t| !t.is_empty()) else {
            self.key_releases.insert(wayland_key, None);
            return None;
        };
        let mut chars = text.chars();
        if let (Some(ch), None) = (chars.next(), chars.next()) {
            if !ch.is_control() {
                if let Some((code, _)) = char_to_key(ch) {
                    let meta2 = meta_for_char(meta, ch, caps);
                    self.key_releases.insert(wayland_key, Some((code, meta2)));
                    self.start_repeat(wayland_key, code, meta2, now);
                    return Some(format!("K 0 {code} {meta2} 0\n"));
                }
            }
        }
        self.key_releases.insert(wayland_key, None);
        if text.chars().any(|c| c.is_control()) {
            return None;
        }
        Some(format!("T {}\n", base64_encode(text.as_bytes())))
    }

    pub fn key_release(&mut self, wayland_key: u32) -> Option<String> {
        if self
            .active_repeat
            .as_ref()
            .is_some_and(|repeat| repeat.wayland_key == wayland_key)
        {
            self.active_repeat = None;
        }
        let release = self.key_releases.remove(&wayland_key);
        match release {
            Some(Some((code, meta))) => Some(format!("K 1 {code} {meta} 0\n")),
            _ => None,
        }
    }

    pub fn release_all(&mut self) -> String {
        self.active_repeat = None;
        let releases: Vec<(u32, (i32, i32))> = self
            .key_releases
            .drain()
            .filter_map(|(key, value)| value.map(|v| (key, v)))
            .map(|(_, v)| (0, v))
            .collect();
        let mut out = String::new();
        for (_, (code, meta)) in releases {
            out.push_str(&format!("K 1 {code} {meta} 0\n"));
        }
        out
    }

    pub fn repeat_due(&mut self, now: Instant) -> Option<String> {
        let repeat = self.active_repeat.as_mut()?;
        if now < repeat.next {
            return None;
        }
        repeat.count += 1;
        repeat.next = now + repeat.interval;
        Some(format!(
            "K 0 {} {} {}\n",
            repeat.keycode, repeat.meta, repeat.count
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_kcm_reverse_mapping() {
        assert_eq!(char_to_key('a'), Some((KEYCODE_A, false)));
        assert_eq!(char_to_key('A'), Some((KEYCODE_A, true)));
        assert_eq!(char_to_key('0'), Some((KEYCODE_0, false)));
        assert_eq!(char_to_key('&'), Some((KEYCODE_0 + 7, true)));
        assert_eq!(char_to_key('?'), Some((KEYCODE_SLASH, true)));
        assert_eq!(char_to_key('é'), None);
        assert_eq!(
            special_keycode(xkb::keysyms::KEY_Return),
            Some(KEYCODE_ENTER)
        );
        assert_eq!(
            special_keycode(xkb::keysyms::KEY_BackSpace),
            Some(KEYCODE_DEL)
        );
        assert_eq!(special_keycode(xkb::keysyms::KEY_Left), Some(21));
    }

    #[test]
    fn caps_adjusted_meta() {
        let meta = meta_for_char(0, 'A', false);
        assert_eq!(meta & META_SHIFT_ON, META_SHIFT_ON);
        let meta = meta_for_char(META_CAPS_LOCK_ON, 'A', true);
        assert_eq!(meta & META_SHIFT_ON, 0);
        assert_eq!(meta & META_CAPS_LOCK_ON, META_CAPS_LOCK_ON);
        let meta = meta_for_char(META_CAPS_LOCK_ON, 'a', true);
        assert_eq!(meta & META_SHIFT_ON, META_SHIFT_ON);
    }

    fn keymap(layout: &str) -> String {
        format!(
            "xkb_keymap {{
 xkb_keycodes {{ include \"evdev+aliases(qwerty)\" }};
 xkb_types {{ include \"complete\" }};
 xkb_compat {{ include \"complete\" }};
 xkb_symbols {{ include \"pc+{layout}+inet(evdev)\" }};
}};"
        )
    }

    #[test]
    fn active_layout_characters_follow_keymap() {
        let now = Instant::now();
        let mut translator = KeyTranslator::new();
        assert!(translator.set_keymap(&keymap("fr")));
        // Physical evdev key 16 is AZERTY 'a'; key 30 is AZERTY 'q'.
        let press = translator.key_press(16, now).unwrap();
        assert_eq!(press, format!("K 0 {} 0 0\n", KEYCODE_A));
        assert_eq!(
            translator.key_release(16).unwrap(),
            format!("K 1 {} 0 0\n", KEYCODE_A)
        );
        let press = translator.key_press(30, now).unwrap();
        assert_eq!(press, format!("K 0 {} 0 0\n", KEYCODE_A + 16));

        assert!(translator.set_keymap(&keymap("us")));
        let press = translator.key_press(16, now).unwrap();
        assert_eq!(press, format!("K 0 {} 0 0\n", KEYCODE_A + 16));
        let press = translator.key_press(30, now).unwrap();
        assert_eq!(press, format!("K 0 {} 0 0\n", KEYCODE_A));
    }

    #[test]
    fn shift_meta_and_special_keys_translate() {
        let now = Instant::now();
        let mut translator = KeyTranslator::new();
        assert!(translator.set_keymap(&keymap("us")));
        translator.set_modifiers(1, 0, 0, 0);
        let shift_meta = META_SHIFT_ON | META_SHIFT_LEFT_ON;
        let press = translator.key_press(16, now).unwrap();
        assert_eq!(press, format!("K 0 {} {shift_meta} 0\n", KEYCODE_A + 16));
        assert_eq!(
            translator.key_release(16).unwrap(),
            format!("K 1 {} {shift_meta} 0\n", KEYCODE_A + 16)
        );
        translator.set_modifiers(0, 0, 0, 0);
        let enter = translator.key_press(28, now).unwrap();
        assert_eq!(enter, format!("K 0 {KEYCODE_ENTER} 0 0\n"));
        assert_eq!(
            translator.key_release(28).unwrap(),
            format!("K 1 {KEYCODE_ENTER} 0 0\n")
        );
    }

    #[test]
    fn host_side_repeat_and_release_all() {
        let now = Instant::now();
        let mut translator = KeyTranslator::new();
        assert!(translator.set_keymap(&keymap("us")));
        translator.set_repeat_info(25, 500);
        assert!(translator.repeat_due(now).is_none());
        translator.key_press(16, now).unwrap();
        assert!(
            translator
                .repeat_due(now + Duration::from_millis(400))
                .is_none()
        );
        let first = translator
            .repeat_due(now + Duration::from_millis(500))
            .unwrap();
        assert_eq!(first, format!("K 0 {} 0 1\n", KEYCODE_A + 16));
        let second = translator
            .repeat_due(now + Duration::from_millis(540))
            .unwrap();
        assert_eq!(second, format!("K 0 {} 0 2\n", KEYCODE_A + 16));
        assert!(translator.key_release(16).is_some());
        assert!(
            translator
                .repeat_due(now + Duration::from_secs(2))
                .is_none()
        );

        translator.key_press(16, now).unwrap();
        assert_eq!(
            translator.release_all(),
            format!("K 1 {} 0 0\n", KEYCODE_A + 16)
        );
        assert_eq!(translator.release_all(), "");
    }

    #[test]
    fn base64_matches_standard() {
        assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
        assert_eq!(base64_encode("é".as_bytes()), "w6k=");
        assert_eq!(base64_encode(b""), "");
    }
}
