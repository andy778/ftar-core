//! Every app and library crate takes its package metadata from `[workspace.package]`: the
//! version, so that a release bumps one line and `--version`, About, crash reports and bundles
//! all name that release; and the rest (MSRV, licence, repository), so a field set once in the
//! root really applies. A field no crate inherits is silently ignored by Cargo: `rust-version`
//! once sat there unused, so no crate declared the MSRV.

use std::path::Path;

/// The `[workspace.package]` fields every shipped crate must inherit.
const INHERITED: &[&str] = &[
    "version",
    "edition",
    "rust-version",
    "license",
    "repository",
];

#[test]
fn shipped_crates_inherit_the_workspace_package_fields() -> Result<(), std::io::Error> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut checked = 0;
    let mut missing = Vec::new();
    for dir in ["apps", "crates"] {
        for entry in std::fs::read_dir(root.join(dir))? {
            let manifest = entry?.path().join("Cargo.toml");
            let text = std::fs::read_to_string(&manifest)?;
            checked += 1;
            for field in INHERITED {
                let line = format!("{field}.workspace = true");
                if !text.lines().any(|l| l.trim() == line) {
                    missing.push(format!("{}: `{line}`", manifest.display()));
                }
            }
        }
    }
    assert!(checked > 0, "no manifests found under {}", root.display());
    assert!(missing.is_empty(), "add to [package]: {missing:#?}");
    Ok(())
}

#[test]
fn the_workspace_declares_every_inherited_field() -> Result<(), std::io::Error> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let text = std::fs::read_to_string(root.join("Cargo.toml"))?;
    for field in INHERITED {
        assert!(
            text.lines()
                .any(|l| l.split('=').next().map(str::trim) == Some(*field)),
            "[workspace.package] has no `{field}`"
        );
    }
    Ok(())
}
