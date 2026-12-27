//! Read-only hex viewer with an interactive TUI and `xxd`-style dumps.

pub mod cli;
pub mod model;
pub mod output;
pub mod tui;

/// Returns the crate binary name.
pub fn bin_name() -> &'static str {
    "rshex"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bin_name_matches_crate() {
        assert_eq!(bin_name(), "rshex");
    }
}
