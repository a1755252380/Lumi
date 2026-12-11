fn main() {
    if std::env::var("PROFILE").as_deref() == Ok("release") {
        println!("cargo:rustc-cdylib-link-arg=/OPT:REF");
        println!("cargo:rustc-cdylib-link-arg=/OPT:ICF");
        println!("cargo:rustc-cdylib-link-arg=/DEBUG:NONE");
        println!("cargo:rustc-cdylib-link-arg=/MANIFEST:NO");
        println!("cargo:rustc-cdylib-link-arg=/FILEALIGN:512");
        println!("cargo:rustc-cdylib-link-arg=/MERGE:.rdata=.text");
        println!("cargo:rustc-cdylib-link-arg=/EMITPOGOPHASEINFO");
        println!("cargo:rustc-cdylib-link-arg=/NOCOFFGRPINFO");
    }
}
