use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Keybind {
    pub key: String,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Keybind {
    pub fn new(key: &str, ctrl: bool, shift: bool, alt: bool) -> Self {
        Self {
            key: key.into(),
            ctrl,
            shift,
            alt,
        }
    }

    pub fn matches(&self, i: &egui::InputState) -> bool {
        key_from_str(&self.key).is_some_and(|k| {
            i.key_pressed(k)
                && i.modifiers.ctrl == self.ctrl
                && i.modifiers.shift == self.shift
                && i.modifiers.alt == self.alt
        })
    }

    pub fn display(&self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.alt {
            parts.push("Alt");
        }
        parts.push(&self.key);
        parts.join("+")
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct KeybindsConfig {
    pub undo: Keybind,
    pub redo: Keybind,
    pub save: Keybind,
    pub delete: Keybind,
    pub test_panel: Keybind,
}

impl Default for KeybindsConfig {
    fn default() -> Self {
        Self {
            undo: Keybind::new("Z", true, false, false),
            redo: Keybind::new("Z", true, true, false),
            save: Keybind::new("S", true, false, false),
            delete: Keybind::new("Delete", false, false, false),
            test_panel: Keybind::new("T", true, true, false),
        }
    }
}

pub fn key_from_str(s: &str) -> Option<egui::Key> {
    match s {
        "A" => Some(egui::Key::A),
        "B" => Some(egui::Key::B),
        "C" => Some(egui::Key::C),
        "D" => Some(egui::Key::D),
        "E" => Some(egui::Key::E),
        "F" => Some(egui::Key::F),
        "G" => Some(egui::Key::G),
        "H" => Some(egui::Key::H),
        "I" => Some(egui::Key::I),
        "J" => Some(egui::Key::J),
        "K" => Some(egui::Key::K),
        "L" => Some(egui::Key::L),
        "M" => Some(egui::Key::M),
        "N" => Some(egui::Key::N),
        "O" => Some(egui::Key::O),
        "P" => Some(egui::Key::P),
        "Q" => Some(egui::Key::Q),
        "R" => Some(egui::Key::R),
        "S" => Some(egui::Key::S),
        "T" => Some(egui::Key::T),
        "U" => Some(egui::Key::U),
        "V" => Some(egui::Key::V),
        "W" => Some(egui::Key::W),
        "X" => Some(egui::Key::X),
        "Y" => Some(egui::Key::Y),
        "Z" => Some(egui::Key::Z),
        "0" => Some(egui::Key::Num0),
        "1" => Some(egui::Key::Num1),
        "2" => Some(egui::Key::Num2),
        "3" => Some(egui::Key::Num3),
        "4" => Some(egui::Key::Num4),
        "5" => Some(egui::Key::Num5),
        "6" => Some(egui::Key::Num6),
        "7" => Some(egui::Key::Num7),
        "8" => Some(egui::Key::Num8),
        "9" => Some(egui::Key::Num9),
        "Delete" => Some(egui::Key::Delete),
        "Backspace" => Some(egui::Key::Backspace),
        "Enter" => Some(egui::Key::Enter),
        "Escape" => Some(egui::Key::Escape),
        "F1" => Some(egui::Key::F1),
        "F2" => Some(egui::Key::F2),
        "F3" => Some(egui::Key::F3),
        "F4" => Some(egui::Key::F4),
        "F5" => Some(egui::Key::F5),
        "F6" => Some(egui::Key::F6),
        "F7" => Some(egui::Key::F7),
        "F8" => Some(egui::Key::F8),
        "F9" => Some(egui::Key::F9),
        "F10" => Some(egui::Key::F10),
        "F11" => Some(egui::Key::F11),
        "F12" => Some(egui::Key::F12),
        _ => None,
    }
}

pub fn key_to_str(k: egui::Key) -> Option<&'static str> {
    match k {
        egui::Key::A => Some("A"),
        egui::Key::B => Some("B"),
        egui::Key::C => Some("C"),
        egui::Key::D => Some("D"),
        egui::Key::E => Some("E"),
        egui::Key::F => Some("F"),
        egui::Key::G => Some("G"),
        egui::Key::H => Some("H"),
        egui::Key::I => Some("I"),
        egui::Key::J => Some("J"),
        egui::Key::K => Some("K"),
        egui::Key::L => Some("L"),
        egui::Key::M => Some("M"),
        egui::Key::N => Some("N"),
        egui::Key::O => Some("O"),
        egui::Key::P => Some("P"),
        egui::Key::Q => Some("Q"),
        egui::Key::R => Some("R"),
        egui::Key::S => Some("S"),
        egui::Key::T => Some("T"),
        egui::Key::U => Some("U"),
        egui::Key::V => Some("V"),
        egui::Key::W => Some("W"),
        egui::Key::X => Some("X"),
        egui::Key::Y => Some("Y"),
        egui::Key::Z => Some("Z"),
        egui::Key::Num0 => Some("0"),
        egui::Key::Num1 => Some("1"),
        egui::Key::Num2 => Some("2"),
        egui::Key::Num3 => Some("3"),
        egui::Key::Num4 => Some("4"),
        egui::Key::Num5 => Some("5"),
        egui::Key::Num6 => Some("6"),
        egui::Key::Num7 => Some("7"),
        egui::Key::Num8 => Some("8"),
        egui::Key::Num9 => Some("9"),
        egui::Key::Delete => Some("Delete"),
        egui::Key::Backspace => Some("Backspace"),
        egui::Key::Enter => Some("Enter"),
        egui::Key::Escape => Some("Escape"),
        egui::Key::F1 => Some("F1"),
        egui::Key::F2 => Some("F2"),
        egui::Key::F3 => Some("F3"),
        egui::Key::F4 => Some("F4"),
        egui::Key::F5 => Some("F5"),
        egui::Key::F6 => Some("F6"),
        egui::Key::F7 => Some("F7"),
        egui::Key::F8 => Some("F8"),
        egui::Key::F9 => Some("F9"),
        egui::Key::F10 => Some("F10"),
        egui::Key::F11 => Some("F11"),
        egui::Key::F12 => Some("F12"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_str_roundtrips_for_all_supported_keys() {
        let keys = [
            "A",
            "B",
            "C",
            "D",
            "E",
            "F",
            "G",
            "H",
            "I",
            "J",
            "K",
            "L",
            "M",
            "N",
            "O",
            "P",
            "Q",
            "R",
            "S",
            "T",
            "U",
            "V",
            "W",
            "X",
            "Y",
            "Z",
            "0",
            "1",
            "2",
            "3",
            "4",
            "5",
            "6",
            "7",
            "8",
            "9",
            "Delete",
            "Backspace",
            "Enter",
            "Escape",
            "F1",
            "F2",
            "F3",
            "F4",
            "F5",
            "F6",
            "F7",
            "F8",
            "F9",
            "F10",
            "F11",
            "F12",
        ];
        for s in keys {
            let key = key_from_str(s).unwrap_or_else(|| panic!("missing mapping for {s}"));
            assert_eq!(key_to_str(key), Some(s));
        }
    }

    #[test]
    fn unknown_and_lowercase_keys_are_rejected() {
        assert_eq!(key_from_str("a"), None);
        assert_eq!(key_from_str("Space"), None);
        assert_eq!(key_from_str(""), None);
        assert_eq!(key_to_str(egui::Key::Space), None);
    }

    #[test]
    fn keybind_display_orders_modifiers() {
        assert_eq!(Keybind::new("Z", true, false, false).display(), "Ctrl+Z");
        assert_eq!(
            Keybind::new("Z", true, true, false).display(),
            "Ctrl+Shift+Z"
        );
        assert_eq!(
            Keybind::new("F5", true, true, true).display(),
            "Ctrl+Shift+Alt+F5"
        );
        assert_eq!(
            Keybind::new("Delete", false, false, false).display(),
            "Delete"
        );
        assert_eq!(Keybind::new("A", false, true, false).display(), "Shift+A");
    }

    #[test]
    fn default_config_matches_documented_shortcuts() {
        let cfg = KeybindsConfig::default();
        assert_eq!(cfg.undo.key, "Z");
        assert!(cfg.undo.ctrl && !cfg.undo.shift && !cfg.undo.alt);
        assert_eq!(cfg.redo.key, "Z");
        assert!(cfg.redo.ctrl && cfg.redo.shift && !cfg.redo.alt);
        assert_eq!(cfg.save.key, "S");
        assert!(cfg.save.ctrl && !cfg.save.shift && !cfg.save.alt);
        assert_eq!(cfg.delete.key, "Delete");
        assert!(!cfg.delete.ctrl && !cfg.delete.shift && !cfg.delete.alt);
        assert_eq!(cfg.test_panel.key, "T");
        assert!(cfg.test_panel.ctrl && cfg.test_panel.shift && !cfg.test_panel.alt);
    }
}
