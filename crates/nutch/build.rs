fn main() {
    println!("cargo:rerun-if-changed=nutch.exe.manifest");
    for icon in ["nutch", "nutch-light", "nutch-dark"] {
        println!("cargo:rerun-if-changed=assets/{icon}.ico");
    }
    embed_resource::compile("nutch.rc", embed_resource::NONE)
        .manifest_required()
        .expect("failed to embed the application manifest and icon");
}
