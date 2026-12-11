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
    assert_eq!(mount_gate(false, false, &DeviceState::Ready), Gate::Proceed);
    assert_eq!(
        mount_gate(true, false, &DeviceState::Ready),
        Gate::AlreadyMounted
    );
    assert_eq!(
        mount_gate(true, true, &DeviceState::Ready),
        Gate::AlreadyMounted
    );
    assert_eq!(mount_gate(false, true, &DeviceState::Ready), Gate::Busy);
    assert_eq!(mount_gate(false, false, &DeviceState::Ejecting), Gate::Busy);
}

#[test]
fn eject_gate_blocks_overlapping_work() {
    assert_eq!(eject_gate(true, false), EjectGate::Proceed);
    assert_eq!(eject_gate(true, true), EjectGate::Busy);
    assert_eq!(eject_gate(false, true), EjectGate::Busy);
    assert_eq!(eject_gate(false, false), EjectGate::NotMounted);
}
