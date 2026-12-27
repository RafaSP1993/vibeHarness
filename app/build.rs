fn main() {
    // Only the commands listed here can be allowed in a capability.
    let commands = tauri_build::AppManifest::new().commands(&["app_status"]);
    let attributes = tauri_build::Attributes::new().app_manifest(commands);
    tauri_build::try_build(attributes).expect("the Tauri configuration is valid");
}
