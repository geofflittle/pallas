use std::fs;
use std::path::PathBuf;

use builder_actions::build::build;
use builder_actions::outcome::Stop;

fn package(name: &str, main: &str) -> PathBuf {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let manifest = format!("[package]\nname = \"{name}\"\nedition = \"2024\"\n\n[workspace]\n");

    fs::create_dir_all(directory.join("src")).unwrap();
    fs::write(directory.join("Cargo.toml"), manifest).unwrap();
    fs::write(directory.join("src/main.rs"), main).unwrap();
    directory
}

#[test]
fn a_package_that_builds_gives_its_program() {
    let directory = package("complete-program", "fn main() {}");

    assert!(build("complete-program", &directory).unwrap().exists());
}

#[test]
fn a_missing_item_is_a_gap_that_names_it() {
    let directory = package("missing-item", "use std::absent_item;\nfn main() {}");
    let result = build("missing-item", &directory);

    assert!(
        matches!(&result, Err(Stop::Gap(reason)) if reason.contains("std::absent_item")),
        "{result:?}"
    );
}

#[test]
fn another_error_is_a_setup_failure_that_names_it() {
    let directory = package("other-error", "fn main() { let _: u8 = \"text\"; }");
    let result = build("other-error", &directory);

    assert!(
        matches!(&result, Err(Stop::Setup(reason)) if reason.contains("mismatched types")),
        "{result:?}"
    );
}
