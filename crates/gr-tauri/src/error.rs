pub fn command_error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_the_display_string() {
        assert_eq!(command_error("boom"), "boom");
        assert_eq!(
            command_error(std::io::Error::new(std::io::ErrorKind::NotFound, "nope")),
            "nope"
        );
    }
}
