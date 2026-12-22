use crate::util::*;

pub fn run(_args: Vec<String>) -> Res<i32> {
    Err("sin implementar".into())
}

/// Applies the generated colours to KDE/Qt apps. Called after a wallpaper change.
pub fn apply() -> Res {
    Ok(())
}

/// Same as `apply`, with the scheme already chosen.
pub fn apply_variant(_variant: &str) -> Res {
    apply()
}
