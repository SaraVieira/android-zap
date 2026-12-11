use super::*;

#[test]
fn root_has_fixed_id() {
    let m = IdMap::new("/sdcard");
    assert_eq!(m.path(ROOT_ID).as_deref(), Some("/sdcard"));
    assert_eq!(m.id_for("/sdcard"), ROOT_ID);
}

#[test]
fn ids_are_stable_and_unique() {
    let m = IdMap::new("/sdcard");
    let a = m.id_for("/sdcard/a");
    let b = m.id_for("/sdcard/b");
    assert_ne!(a, b);
    assert_eq!(m.id_for("/sdcard/a"), a);
    assert!(a > ROOT_ID && b > ROOT_ID);
}

#[test]
fn rename_moves_descendants_and_keeps_ids() {
    let m = IdMap::new("/sdcard");
    let dir = m.id_for("/sdcard/DCIM");
    let file = m.id_for("/sdcard/DCIM/a.jpg");
    m.rename("/sdcard/DCIM", "/sdcard/Camera");
    assert_eq!(m.path(dir).as_deref(), Some("/sdcard/Camera"));
    assert_eq!(m.path(file).as_deref(), Some("/sdcard/Camera/a.jpg"));
    assert_eq!(m.id_for("/sdcard/Camera/a.jpg"), file);
}

#[test]
fn rename_does_not_touch_sibling_prefixes() {
    let m = IdMap::new("/sdcard");
    let other = m.id_for("/sdcard/DCIM2");
    m.id_for("/sdcard/DCIM");
    m.rename("/sdcard/DCIM", "/sdcard/X");
    assert_eq!(m.path(other).as_deref(), Some("/sdcard/DCIM2"));
}

#[test]
fn forget_drops_mapping() {
    let m = IdMap::new("/sdcard");
    let a = m.id_for("/sdcard/a");
    m.forget("/sdcard/a");
    assert!(m.path(a).is_none());
    assert_ne!(m.id_for("/sdcard/a"), a);
}

#[test]
fn forget_drops_descendants_only() {
    let m = IdMap::new("/sdcard");
    let d = m.id_for("/sdcard/D");
    let child = m.id_for("/sdcard/D/a");
    let sibling = m.id_for("/sdcard/D2");
    m.forget("/sdcard/D");
    assert!(m.path(d).is_none());
    assert!(m.path(child).is_none());
    assert_eq!(m.path(sibling).as_deref(), Some("/sdcard/D2"));
}

#[test]
fn rename_over_existing_drops_target_subtree() {
    let m = IdMap::new("/sdcard");
    let old = m.id_for("/a/T/x");
    let new = m.id_for("/a/F/x");
    m.rename("/a/F", "/a/T");
    assert!(m.path(old).is_none());
    assert_eq!(m.path(new).as_deref(), Some("/a/T/x"));
    assert_eq!(m.id_for("/a/T/x"), new);
}

#[test]
fn rename_to_same_path_keeps_ids() {
    let m = IdMap::new("/sdcard");
    let dir = m.id_for("/sdcard/D");
    let file = m.id_for("/sdcard/D/a");
    m.rename("/sdcard/D", "/sdcard/D");
    assert_eq!(m.path(dir).as_deref(), Some("/sdcard/D"));
    assert_eq!(m.path(file).as_deref(), Some("/sdcard/D/a"));
}
