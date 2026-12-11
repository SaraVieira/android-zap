use super::*;

#[test]
fn recognises_adb_interfaces() {
    assert!(is_adb_interface(0xff, 0x42, 0x01));
    assert!(is_adb_interface(0xdc, 0x02, 0x01));
    assert!(!is_adb_interface(0x06, 0x01, 0x01));
}

#[test]
fn classifies_devices() {
    assert_eq!(classify(0x1234, &[(0xff, 0x42, 0x01)]), Some(UsbKind::Adb));
    assert_eq!(
        classify(0x18d1, &[(0x06, 0x01, 0x01)]),
        Some(UsbKind::NeedsDebugging)
    );
    assert_eq!(classify(0x05ac, &[(0x03, 0x01, 0x02)]), None);
}

#[test]
fn keys_are_stable_per_port() {
    assert_eq!(device_key(1, 7), "usb-001-007");
}
