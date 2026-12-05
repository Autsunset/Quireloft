fn main() {
    println!("cargo:rerun-if-changed=assets/icon.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    embed_resource::compile_for("assets/icon.rc", ["quireloft-native"], embed_resource::NONE)
        .manifest_required()
        .expect("could not embed the Quireloft Windows icon");
}
