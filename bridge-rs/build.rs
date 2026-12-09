fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    embed_resource::compile_for("app.rc", ["ika-bridge"], embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}
