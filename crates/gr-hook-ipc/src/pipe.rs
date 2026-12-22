/// Builds the Windows named-pipe name both the host (server) and the in-game runtime
/// (client) derive from the target process id, e.g. `\\.\pipe\gr_hook_12345`.
///
/// Keyed by pid so concurrent sessions against different games never collide.
pub fn pipe_name(pid: u32) -> String {
    format!(r"\\.\pipe\gr_hook_{pid}")
}

#[cfg(test)]
mod tests {
    use super::pipe_name;

    #[test]
    fn pipe_name_is_pid_scoped() {
        assert_eq!(pipe_name(12345), r"\\.\pipe\gr_hook_12345");
        assert_ne!(pipe_name(1), pipe_name(2));
    }
}
