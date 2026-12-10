fn main() {
    println!("cargo:rerun-if-env-changed=MELDORI_BUILD_VERSION");
}
