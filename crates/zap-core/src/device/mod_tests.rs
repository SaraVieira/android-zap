use super::*;
use serde_json::json;

#[test]
fn device_status_serializes_for_the_ui() {
    let status = DeviceStatus {
        id: "usb-001-002".into(),
        name: "Pixel 8".into(),
        state: DeviceState::Mounted {
            mount_point: "/Users/x/Android ZAP/Pixel 8".into(),
            uploading: 2,
        },
    };
    assert_eq!(
        serde_json::to_value(&status).unwrap(),
        json!({
            "id": "usb-001-002",
            "name": "Pixel 8",
            "state": { "kind": "mounted", "mountPoint": "/Users/x/Android ZAP/Pixel 8", "uploading": 2 }
        })
    );
    assert_eq!(
        serde_json::to_value(DeviceState::AwaitingAuth).unwrap(),
        json!({ "kind": "awaitingAuth" })
    );
    assert_eq!(
        serde_json::to_value(DeviceState::Error {
            message: "x".into()
        })
        .unwrap(),
        json!({ "kind": "error", "message": "x" })
    );
}

#[test]
fn mount_gate_blocks_overlapping_work() {
    assert_eq!(mount_gate(false, false), Gate::Proceed);
    assert_eq!(mount_gate(true, false), Gate::AlreadyMounted);
    assert_eq!(mount_gate(true, true), Gate::AlreadyMounted);
    assert_eq!(mount_gate(false, true), Gate::Busy);
}

#[test]
fn eject_gate_takes_every_mount_only_when_idle() {
    let mut mounts = vec![7, 8];
    assert_eq!(eject_gate(&mut mounts, true), EjectGate::Busy);
    assert_eq!(mounts, vec![7, 8]);
    assert_eq!(
        eject_gate(&mut mounts, false),
        EjectGate::Proceed(vec![7, 8])
    );
    assert!(mounts.is_empty());
    assert_eq!(eject_gate(&mut mounts, false), EjectGate::NotMounted);
    assert_eq!(eject_gate::<u8>(&mut Vec::new(), true), EjectGate::Busy);
}

#[test]
fn auth_retries_back_off_then_stop() {
    assert_eq!(auth_retry_delay(0), Some(Duration::from_secs(10)));
    assert_eq!(auth_retry_delay(1), Some(Duration::from_secs(30)));
    assert_eq!(auth_retry_delay(2), Some(Duration::from_secs(60)));
    assert_eq!(auth_retry_delay(3), None);
    assert_eq!(auth_retry_delay(u32::MAX), None);
}

#[test]
fn names_being_torn_down_stay_taken() {
    let tearing_down: HashSet<String> = ["Pixel 8".to_string()].into();
    let taken = taken_names(["Galaxy S24".to_string()], &tearing_down);
    assert!(taken.contains(&"Galaxy S24".to_string()));
    assert!(taken.contains(&"Pixel 8".to_string()));
    assert_eq!(names::unique_name("Pixel 8", &taken), "Pixel 8 (2)");
    assert_eq!(
        taken_names(Vec::new(), &HashSet::new()),
        Vec::<String>::new()
    );
}

#[test]
fn sd_volumes_get_unique_sanitized_names() {
    let taken = vec!["Odin 2".to_string()];
    assert_eq!(sd_volume_names("Odin 2", 0, &taken), Vec::<String>::new());
    assert_eq!(sd_volume_names("Odin 2", 1, &taken), vec!["Odin 2 SD"]);
    assert_eq!(
        sd_volume_names("Odin 2", 2, &taken),
        vec!["Odin 2 SD", "Odin 2 SD 2"]
    );
    let taken = vec!["Odin 2".to_string(), "Odin 2 SD".to_string()];
    assert_eq!(sd_volume_names("Odin 2", 1, &taken), vec!["Odin 2 SD (2)"]);
    let long = "x".repeat(200);
    let taken = vec![long.clone()];
    assert_eq!(
        sd_volume_names(&long, 2, &taken),
        vec![format!("{long} (2)"), format!("{long} (3)")]
    );
}

#[test]
fn partial_eject_keeps_only_the_busy_volumes() {
    let results: Vec<EjectResult<u8, char>> = vec![
        ("Odin 2".into(), Err(('a', "Resource busy".into()))),
        ("Odin 2 SD".into(), Ok(1)),
        ("Odin 2 SD 2".into(), Err(('c', "in use".into()))),
    ];
    let sorted = sort_ejects(results);
    assert_eq!(sorted.done, vec![("Odin 2 SD".to_string(), 1)]);
    assert_eq!(
        sorted.kept,
        vec![
            ("Odin 2".to_string(), 'a'),
            ("Odin 2 SD 2".to_string(), 'c')
        ]
    );
    assert_eq!(sorted.reason.as_deref(), Some("Resource busy"));

    let clean: Vec<EjectResult<u8, char>> =
        vec![("Odin 2".into(), Ok(0)), ("Odin 2 SD".into(), Ok(2))];
    let sorted = sort_ejects(clean);
    assert_eq!(sorted.done.len(), 2);
    assert!(sorted.kept.is_empty());
    assert_eq!(sorted.reason, None);
}

#[test]
fn in_use_message_names_every_busy_volume() {
    assert_eq!(
        in_use_message(&["Odin 2 SD".to_string()], "Resource busy"),
        "Odin 2 SD is in use (Resource busy). Close any files open on the phone and try again."
    );
    assert_eq!(
        in_use_message(&["Odin 2".to_string(), "Odin 2 SD".to_string()], "in use"),
        "Odin 2, Odin 2 SD are in use (in use). Close any files open on the phone and try again."
    );
}

#[test]
fn names_in_use_cover_every_volume_of_other_devices() {
    let others = [
        (
            "Odin 2".to_string(),
            vec!["Odin 2".to_string(), "Odin 2 SD".to_string()],
        ),
        ("Pixel 8".to_string(), Vec::new()),
    ];
    let mut names = volume_names_in_use(others);
    names.sort();
    assert_eq!(names, vec!["Odin 2", "Odin 2 SD", "Pixel 8"]);
}
