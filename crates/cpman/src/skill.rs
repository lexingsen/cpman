//! The Claude skill shipped inside the binary.

use std::path::PathBuf;

pub const SKILL_MD: &str = include_str!("../../../skills/cpman/SKILL.md");

pub fn install_path() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".claude").join("skills").join("cpman").join("SKILL.md")
}
