//! Counters, quotes and list markers, as text.
pub(crate) fn is_known(name: &str) -> bool {
    matches!(name, "disc" | "decimal")
}
