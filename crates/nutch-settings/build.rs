fn main() {
    println!("cargo:rerun-if-changed=nutch-settings.exe.manifest");
    embed_resource::compile("nutch-settings.rc", embed_resource::NONE)
        .manifest_required()
        .expect("failed to embed the application manifest");
}
