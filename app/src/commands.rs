/// The commands that a capability can allow. `build.rs` reads this list too.
pub(crate) const COMMANDS: &[&str] = &[
    "app_status",
    "protected_open",
    "link_open",
    "approvals_list",
    "approvals_decide",
    "provider_keys_list",
    "provider_key_set",
    "provider_key_delete",
    "domains_list",
    "domains_save",
    "budgets_get",
    "budgets_save",
];
