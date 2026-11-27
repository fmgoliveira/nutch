fn main() {
    println!("cargo:rerun-if-changed=nutch.exe.manifest");
    println!("cargo:rerun-if-changed=assets/nutch.ico");
    embed_resource::compile("nutch.rc", embed_resource::NONE)
        .manifest_required()
        .expect("failed to embed the application manifest and icon");
}
