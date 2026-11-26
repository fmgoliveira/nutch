fn main() {
    println!("cargo:rerun-if-changed=nutch.exe.manifest");
    embed_resource::compile("nutch.rc", embed_resource::NONE)
        .manifest_required()
        .expect("failed to embed the application manifest");
}
