use super::*;

#[test]
fn missing_file_gives_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config::load(&dir.path().join("config.json"));
    assert_eq!(config, Config::default());
    assert!(config.auto_mount && config.open_finder_on_mount && !config.setup_guide_seen);
}

#[test]
fn save_then_load_roundtrips() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/config.json");
    let config = Config {
        auto_mount: false,
        open_finder_on_mount: true,
        setup_guide_seen: true,
    };
    config.save(&path).unwrap();
    assert_eq!(Config::load(&path), config);
}

#[test]
fn partial_file_fills_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    std::fs::write(&path, r#"{"autoMount": false}"#).unwrap();
    let config = Config::load(&path);
    assert!(!config.auto_mount);
    assert!(config.open_finder_on_mount);
}

#[test]
fn invalid_json_gives_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    std::fs::write(&path, "{not json").unwrap();
    assert_eq!(Config::load(&path), Config::default());
}
