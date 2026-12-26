pub struct Tasks {
    items: Vec<String>,
}

impl Tasks {
    pub fn new() -> Self {
        let items = ["Sketch the home screen", "Review the icon set", "Share a preview"];
        Self { items: items.map(String::from).into() }
    }

    pub fn invoke(&mut self, name: &str, payload: &str) -> Result<String, String> {
        match name {
            "list" => {}
            "add" => {
                let title = payload.trim();
                if title.is_empty() || title.contains(['\n', '\r']) {
                    return Err("Enter a single-line title".into());
                }
                if self.items.iter().any(|item| item == title) {
                    return Err("Task already exists".into());
                }
                self.items.insert(0, title.into());
            }
            "complete" => self.items.retain(|item| item != payload),
            _ => return Err("Unknown command".into()),
        }
        Ok(self.items.join("\n"))
    }
}

#[test]
fn tasks_are_owned_by_rust() {
    let mut tasks = Tasks::new();
    let before = tasks.invoke("list", "").unwrap();
    assert!(tasks.invoke("add", "\n").is_err());
    assert!(tasks.invoke("add", "A\nB").is_err());
    assert!(tasks.invoke("add", " Launch ").unwrap().starts_with("Launch\n"));
    assert!(tasks.invoke("add", "Launch").is_err());
    assert_eq!(tasks.invoke("complete", "Launch").unwrap(), before);
    assert!(tasks.invoke("unknown", "").is_err());
}
