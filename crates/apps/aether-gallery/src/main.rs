slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    if let Ok(exe) = std::env::current_exe() {
        let mut cursor = exe.parent();
        for _ in 0..5 {
            let Some(dir) = cursor else { break };
            let candidate = dir.join("assets/fonts/ChillRoundM.otf");
            if candidate.is_file() {
                if let Ok(bytes) = std::fs::read(candidate) {
                    let blob = slint::fontique_012::fontique::Blob::new(std::sync::Arc::new(bytes));
                    let mut collection = slint::fontique_012::shared_collection();
                    let _ = collection.register_fonts(blob, None);
                }
                break;
            }
            cursor = dir.parent();
        }
    }
    let gallery = Gallery::new()?;
    gallery.on_normalize_name(|name| name.trim().into());
    gallery.run()
}

#[cfg(test)]
mod tests;
