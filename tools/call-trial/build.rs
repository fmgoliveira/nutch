fn main() {
    println!("cargo:rerun-if-changed=call-trial.exe.manifest");
    embed_resource::compile("call-trial.rc", embed_resource::NONE)
        .manifest_required()
        .expect("failed to embed the application manifest");
}
