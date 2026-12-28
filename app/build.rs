include!("src/commands.rs");

fn main() {
    // Only the commands listed there can be allowed in a capability.
    let commands = tauri_build::AppManifest::new().commands(COMMANDS);
    let attributes = tauri_build::Attributes::new().app_manifest(commands);
    tauri_build::try_build(attributes).expect("the Tauri configuration is valid");
}
