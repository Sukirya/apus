#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod tasks;

const FRONTEND: &str = include_str!(concat!(env!("OUT_DIR"), "/app.js"));

fn main() -> Result<(), String> {
    let mut tasks = tasks::Tasks::new();
    let app = apus_app::App::new(FRONTEND).on_command(move |name, payload| tasks.invoke(name, payload));
    match std::env::args().nth(1).as_deref() {
        Some("--check") => app.check(),
        #[cfg(debug_assertions)]
        Some("--dev") => app.dev(concat!(env!("CARGO_MANIFEST_DIR"), "/frontend/src/main.tsx")),
        #[cfg(debug_assertions)]
        Some("--preview") => {
            let png = app.preview(480, 520)?;
            std::fs::create_dir_all("dist").map_err(|e| e.to_string())?;
            std::fs::write("dist/preview.png", png).map_err(|e| e.to_string())
        }
        _ => app.run(),
    }
}
