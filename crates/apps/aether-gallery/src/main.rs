slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let gallery = Gallery::new()?;
    gallery.on_normalize_name(|name| name.trim().into());
    gallery.run()
}

#[cfg(test)]
mod tests;
