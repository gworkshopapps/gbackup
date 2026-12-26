//! A refused rename leaves both passwords where they are, and a backup never
//! takes the name of another, whatever the letter case.

use gbackup_core::config::{Config, Plan};
use gbackup_core::{engine, secrets};

#[test]
fn a_rename_never_costs_a_password() {
    let root = std::env::temp_dir().join(format!("gbackup-names-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::env::remove_var("GBACKUP_PASSWORD");
    std::env::remove_var("GBACKUP_NO_KEYCHAIN");
    secrets::keep_in_memory_for_tests();
    let mut config = Config::load_from(&root).unwrap();
    for name in ["docs", "photos"] {
        let plan: Plan = toml::from_str(&format!("name = {name:?}\nsources = [\"/nowhere\"]\ndestination = \"/nowhere\"")).unwrap();
        config.add_plan(plan).unwrap();
        secrets::set_password(name, &format!("{name}-password")).unwrap();
    }
    let kept = |name: &str| secrets::keychain_password(name).ok();
    for taken in ["photos", "Photos"] {
        assert!(engine::rename_plan(&mut config, "docs", taken).is_err());
        assert_eq!(kept("photos").as_deref(), Some("photos-password"), "the other backup lost its password");
        assert_eq!(kept("docs").as_deref(), Some("docs-password"));
    }
    engine::rename_plan(&mut config, "docs", "Docs").unwrap();
    assert_eq!(kept("Docs").as_deref(), Some("docs-password"));
    engine::rename_plan(&mut config, "Docs", "papers").unwrap();
    assert_eq!((kept("papers").as_deref(), kept("Docs")), (Some("docs-password"), None));
    let _ = std::fs::remove_dir_all(&root);
}
