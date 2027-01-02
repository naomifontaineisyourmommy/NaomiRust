//! Where the program keeps its data.

use std::path::{Path, PathBuf};

/// The `data` folder: of the checkout the program lies in (wherever it was built, GitHub's
/// builds too), else of the checkout it was built from, else beside the program.
/// `built_from` is the root of the workspace at build time.
pub fn data_dir(built_from: &Path) -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    choose(&exe, built_from)
}

fn choose(exe: &Path, built_from: &Path) -> PathBuf {
    let checkout = |dir: &Path| dir.join("crates/app/Cargo.toml").is_file();
    let root = exe.ancestors().skip(1).find(|dir| checkout(dir));
    let root = root.or_else(|| checkout(built_from).then_some(built_from));
    root.or_else(|| exe.parent())
        .unwrap_or(built_from)
        .join("data")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_checkout_of_the_program_comes_first() {
        let temp = std::env::temp_dir().join(format!("tdr-paths-{}", std::process::id()));
        let (here, other, alone) = (temp.join("here"), temp.join("other"), temp.join("alone"));
        for root in [&here, &other] {
            std::fs::create_dir_all(root.join("crates/app")).unwrap();
            std::fs::write(root.join("crates/app/Cargo.toml"), "").unwrap();
        }
        let gone = temp.join("gone");
        let inside = here.join("target/release/app.exe");
        assert_eq!(choose(&inside, &gone), here.join("data"));
        assert_eq!(choose(&inside, &other), here.join("data"));
        assert_eq!(choose(&alone.join("app.exe"), &other), other.join("data"));
        assert_eq!(choose(&alone.join("app.exe"), &gone), alone.join("data"));
        std::fs::remove_dir_all(&temp).unwrap();
    }
}
