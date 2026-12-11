use rusb::{Context, Device, UsbContext};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsbKind {
    Adb,
    NeedsDebugging,
}

pub struct UsbCandidate {
    pub key: String,
    pub kind: UsbKind,
    pub product: Option<String>,
    pub device: Device<Context>,
}

const ANDROID_VENDORS: &[u16] = &[
    0x18d1, 0x04e8, 0x2717, 0x2a70, 0x22b8, 0x1004, 0x0fce, 0x12d1, 0x22d9, 0x0bb4, 0x0b05, 0x17ef,
    0x19d2, 0x2d95, 0x1bbb, 0x2a45, 0x05c6, 0x0e8d,
];

pub fn is_adb_interface(class: u8, subclass: u8, protocol: u8) -> bool {
    protocol == 0x01 && ((class == 0xff && subclass == 0x42) || (class == 0xdc && subclass == 0x02))
}

pub fn classify(vendor_id: u16, interfaces: &[(u8, u8, u8)]) -> Option<UsbKind> {
    if interfaces
        .iter()
        .any(|&(c, s, p)| is_adb_interface(c, s, p))
    {
        Some(UsbKind::Adb)
    } else if ANDROID_VENDORS.contains(&vendor_id) {
        Some(UsbKind::NeedsDebugging)
    } else {
        None
    }
}

pub fn device_key(bus: u8, address: u8) -> String {
    format!("usb-{bus:03}-{address:03}")
}

pub fn scan(context: &Context, known: &HashSet<String>) -> Option<Vec<UsbCandidate>> {
    let devices = context.devices().ok()?;
    let candidates = devices
        .iter()
        .filter_map(|device| {
            let descriptor = device.device_descriptor().ok()?;
            let mut interfaces = Vec::new();
            for n in 0..descriptor.num_configurations() {
                let Ok(config) = device.config_descriptor(n) else {
                    continue;
                };
                for interface in config.interfaces() {
                    for d in interface.descriptors() {
                        interfaces.push((d.class_code(), d.sub_class_code(), d.protocol_code()));
                    }
                }
            }
            let kind = classify(descriptor.vendor_id(), &interfaces)?;
            let key = device_key(device.bus_number(), device.address());
            let product = if known.contains(&key) {
                None
            } else {
                device
                    .open()
                    .ok()
                    .and_then(|h| h.read_product_string_ascii(&descriptor).ok())
            };
            Some(UsbCandidate {
                key,
                kind,
                product,
                device,
            })
        })
        .collect();
    Some(candidates)
}

#[cfg(test)]
#[path = "usb_tests.rs"]
mod tests;
