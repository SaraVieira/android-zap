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
fn eject_gate_takes_the_mount_only_when_idle() {
    let mut mount = Some(7);
    assert_eq!(eject_gate(&mut mount, true), EjectGate::Busy);
    assert_eq!(mount, Some(7));
    assert_eq!(eject_gate(&mut mount, false), EjectGate::Proceed(7));
    assert_eq!(mount, None);
    assert_eq!(eject_gate(&mut mount, false), EjectGate::NotMounted);
    assert_eq!(eject_gate::<u8>(&mut None, true), EjectGate::Busy);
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
