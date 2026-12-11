pub fn unique_name(base: &str, taken: &[String]) -> String {
    if !taken.iter().any(|t| t == base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base} ({n})"))
        .find(|candidate| !taken.contains(candidate))
        .expect("unbounded range")
}

pub fn volume_names(device: &str, extra: usize) -> Vec<String> {
    std::iter::once(device.to_string())
        .chain((1..=extra).map(|n| match n {
            1 => format!("{device} SD"),
            n => format!("{device} SD {n}"),
        }))
        .collect()
}

#[cfg(test)]
#[path = "names_tests.rs"]
mod tests;
