#[tauri::command]
#[specta::specta]
pub fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greets_by_name() {
        assert_eq!(
            greet("World"),
            "Hello, World! You've been greeted from Rust!"
        );
        assert_eq!(greet(""), "Hello, ! You've been greeted from Rust!");
    }
}
