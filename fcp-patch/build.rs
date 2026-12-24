fn main() {
    println!("cargo:rustc-link-lib=framework=CoreText");
    println!("cargo:rustc-link-lib=framework=CoreFoundation");
    // Для interpose dylib нужен именно flat_namespace НЕ нужен — macOS
    // двухуровневый namespace работает с __interpose штатно.
}
