use super::*;
use zap_core::device::{DeviceState, DeviceStatus};

fn device(id: &str, name: &str, state: DeviceState) -> DeviceStatus {
    DeviceStatus {
        id: id.into(),
        name: name.into(),
        state,
    }
}

fn labels(lines: &[Line]) -> Vec<String> {
    lines
        .iter()
        .map(|l| match l {
            Line::Item { label, .. } => label.clone(),
            Line::Separator => "---".into(),
        })
        .collect()
}

#[test]
fn empty_menu_says_no_phones() {
    assert_eq!(
        labels(&menu_model(&[])),
        vec![
            "No phones connected",
            "---",
            "Settings…",
            "Quit Android ZAP"
        ]
    );
}

#[test]
fn mounted_phone_gets_open_and_eject() {
    let state = DeviceState::Mounted {
        mount_point: "/m".into(),
        uploading: 0,
    };
    let lines = menu_model(&[device("a", "Pixel 8", state)]);
    assert_eq!(
        lines[0],
        Line::Item {
            id: "open:a".into(),
            label: "Pixel 8 — Mounted".into(),
            enabled: true
        }
    );
    assert_eq!(
        lines[1],
        Line::Item {
            id: "eject:a".into(),
            label: "Eject Pixel 8".into(),
            enabled: true
        }
    );
}

#[test]
fn uploading_count_is_pluralised() {
    let one = DeviceState::Mounted {
        mount_point: "/m".into(),
        uploading: 1,
    };
    let many = DeviceState::Mounted {
        mount_point: "/m".into(),
        uploading: 3,
    };
    assert_eq!(state_label(&one), "Uploading 1 file…");
    assert_eq!(state_label(&many), "Uploading 3 files…");
}

#[test]
fn needs_debugging_links_to_setup_and_waiting_states_are_disabled() {
    let lines = menu_model(&[
        device("a", "Galaxy", DeviceState::NeedsDebugging),
        device("b", "Pixel", DeviceState::AwaitingAuth),
    ]);
    assert_eq!(
        lines[0],
        Line::Item {
            id: "setup:a".into(),
            label: "Galaxy — Needs USB debugging".into(),
            enabled: true
        }
    );
    assert_eq!(
        lines[1],
        Line::Item {
            id: "info:b".into(),
            label: "Pixel — Tap Allow on your phone".into(),
            enabled: false
        }
    );
}

#[test]
fn identical_menu_is_not_rebuilt() {
    let a = menu_model(&[]);
    let b = menu_model(&[]);
    assert!(!menu_changed(&a, &b));
    let c = menu_model(&[device("1", "Pixel", DeviceState::Ready)]);
    assert!(menu_changed(&a, &c));
}
