use super::*;

#[test]
fn tree_always_contains_its_root() {
    assert!(process_tree(std::process::id()).contains(&std::process::id()));
    // A pid that owns nothing still yields exactly itself.
    assert_eq!(process_tree(u32::MAX), HashSet::from([u32::MAX]));
}

#[test]
fn spawned_child_is_in_the_parent_tree_but_not_the_reverse() {
    let mut child = std::process::Command::new("cmd")
        .args(["/c", "pause"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("spawn cmd");
    let child_pid = child.id();
    let own_pid = std::process::id();

    let ours = process_tree(own_pid);
    let theirs = process_tree(child_pid);

    let _ = child.kill();
    let _ = child.wait();

    assert!(ours.contains(&child_pid), "child missing from our tree");
    assert!(
        !theirs.contains(&own_pid),
        "walk must not climb to the parent"
    );
}

#[test]
fn rejects_recycled_parents_and_walks_unknown_times_once() {
    let mut entries = [
        (7, 5),
        (2, 1),
        (6, 4),
        (0, 1),
        (4, 1),
        (3, 2),
        (5, 1),
        (8, 3),
        (9, 5),
    ];
    let mut queried = HashSet::new();
    let tree = descendants(1, &mut entries, |pid| {
        assert!(queried.insert(pid), "repeated timestamp lookup for {pid}");
        match pid {
            1 => Some(10),
            2 => Some(11),
            3 => Some(10), // Older than its alleged parent.
            4 => Some(9),  // Older than the root.
            5 => None,     // Protected process.
            7 | 9 => Some(12),
            _ => panic!("unreachable pid {pid}"),
        }
    });
    assert_eq!(tree, HashSet::from([1, 2, 5, 7, 9]));
    assert_eq!(queried, HashSet::from([1, 2, 3, 4, 5, 7, 9]));
}

#[test]
fn cycles_terminate_and_equal_creation_times_are_plausible() {
    let mut entries = [(1, 3), (2, 1), (3, 2), (0, 1)];
    assert_eq!(
        descendants(1, &mut entries, |_| Some(1)),
        HashSet::from([1, 2, 3])
    );
}

#[test]
fn childless_root_never_opens_process_handles() {
    let mut entries = [(1, 1), (0, 1), (3, 2)];
    assert_eq!(
        descendants(1, &mut entries, |_| panic!("no valid child")),
        HashSet::from([1])
    );
}
