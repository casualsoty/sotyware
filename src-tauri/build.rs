fn main() {
    request_recorder_guard();
    test_profile_guard();
    // Declaring the app's commands makes each one need a permission
    // (`allow-<command>`) in a capability, instead of being open to every window.
    let mut attributes =
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&[
            "operating_mode",
            "list_features",
            "set_feature_enabled",
            "appearance_theme",
            "set_appearance_theme",
            "list_cloud_providers",
            "list_cloud_accounts",
            "add_cloud_account",
            "update_cloud_account",
            "remove_cloud_account",
            "check_cloud_account",
            "list_cloud_folder",
            "download_cloud_file",
            "cancel_cloud_download",
            "retry_cloud_download",
            "upload_cloud_files",
            "cancel_cloud_upload",
            "retry_cloud_upload",
            "plan_cloud_operation",
            "discard_cloud_operation_plan",
            "start_cloud_operation",
            "cancel_cloud_operation",
            "retry_cloud_operation",
            "create_cloud_folder",
            "cloud_object_properties",
            "preview_cloud_file",
            "search_cloud_folder",
            "list_cloud_deleted",
            "share_cloud_file",
            "upload_cloud_folder",
            "download_cloud_items",
            "cancel_cloud_items_download",
            "retry_cloud_items_download",
            "list_cloud_places",
            "set_cloud_favorite",
            "record_cloud_recent",
            "clear_cloud_recent",
            "watch_cloud_drops",
            "unwatch_cloud_drops",
            "upload_cloud_drop",
            "list_cloud_recovery",
            "inspect_cloud_recovery",
            "dismiss_cloud_recovery",
            "list_cloud_incomplete_uploads",
            "abort_cloud_incomplete_upload",
            "storage_usage_overview",
            "measure_storage_usage",
            "cancel_storage_usage",
            "list_backups",
            "save_backup_job",
            "remove_backup_job",
            "start_backup_task",
            "cancel_backup_task",
            "list_backup_snapshots",
            "restore_backup",
            "export_backup_manifest",
            "check_backup_protection",
            "backup_snapshot_details",
            "delete_backup_snapshot",
            "find_gw2_folders",
            "save_gw2_backup_job",
            "account_status",
            "account_register",
            "account_verify",
            "account_sign_in",
            "account_sign_out",
            "account_set_up_sync",
            "account_check_recovery_key",
            "account_unlock",
            "account_request_approval",
            "account_approval_status",
            "account_enrollments",
            "account_answer_enrollment",
            "account_devices",
            "account_revoke_device",
            "account_rotate_keys",
            "account_sync",
            "account_accept_sync_more",
            "account_resolve_conflict",
            "account_change_password",
            "account_reset_password",
            "account_delete",
            "account_cancel_deletion",
            "account_use_server",
            "account_server_info",
            "account_update_server",
            "update_status",
            "check_for_update",
            "install_update",
            "cancel_update",
            "postpone_update",
            "restart_after_update",
            "list_folder_syncs",
            "watch_folder_syncs",
            "unwatch_folder_syncs",
            "choose_sync_folder",
            "discard_sync_folder_choice",
            "enable_folder_sync",
            "set_folder_sync_paused",
            "sync_folder_now",
            "retry_folder_sync",
            "set_folder_sync_interval",
            "disable_folder_sync",
            "change_sync_folder",
            "open_sync_folder",
            "folder_sync_details",
            "resolve_folder_sync_conflict",
            "answer_folder_sync_deletions",
            "open_github_page",
            "app_size",
            "automation_status",
            "watch_automation",
            "unwatch_automation",
            "automation_config",
            "start_clicker",
            "play_macro",
            "start_recording",
            "set_automation_paused",
            "stop_automation",
            "save_recording",
            "discard_recording",
            "list_macros",
            "get_macro",
            "create_macro",
            "save_macro",
            "update_macro_info",
            "duplicate_macro",
            "delete_macro",
            "create_profile",
            "save_profile",
            "delete_profile",
            "activate_profile",
            "set_default_profile",
            "save_automation_settings",
            "export_automation",
            "import_automation",
            "capture_cursor_position",
            "capture_active_window",
            "screen_layout",
            "watch_overlay",
            "unwatch_overlay",
            "overlay_config",
            "save_overlay_settings",
            "reset_overlay",
            "set_overlay_visible",
            "set_overlay_mode",
            "set_overlay_collapsed",
            "set_overlay_opacity",
            "open_overlay_settings",
            "open_note_link",
            "list_notes",
            "create_note",
            "save_note",
            "delete_note",
            "duplicate_note",
            "set_note_pinned",
            "move_note",
            "select_note",
            "close_note",
            "keep_notes_for_program",
            "coins_status",
            "coins_next_coin",
            "coins_collect",
            "backpack_contents",
            "backpack_move",
            "calendar_status",
            "calendar_link",
            "calendar_cancel_link",
            "calendar_unlink",
            "calendar_events",
            "calendar_save_event",
            "calendar_delete_event",
            "volume_mixer",
            "set_mixer_level",
            "set_mixer_muted",
            "network_status",
            "network_traffic",
            "network_connections",
            "network_history",
            "clear_network_history",
            "find_public_addresses",
            "trace_network_route",
            "location_data_status",
            "download_location_data",
            "cancel_location_download",
            "delete_location_data",
            "locate_addresses",
            "open_location_source",
            "run_speed_test",
            "cancel_speed_test",
            "performance_reading",
        ]));
    if windows_msvc_target() {
        attributes = attributes
            .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest());
        embed_windows_manifest();
    }
    tauri_build::try_build(attributes).expect("failed to run tauri-build");
}

fn windows_msvc_target() -> bool {
    std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
}

/// Windows: the Common Controls v6 manifest (the one tauri-build would
/// embed, `windows-app-manifest.xml`) is embedded by the linker into every
/// linked artifact, not as a resource of the app binary only. Unit tests that
/// build a Tauri app on the mock runtime link code importing
/// `TaskDialogIndirect` and the window-subclass functions, which only
/// Common Controls v6 exports: without the manifest the test binary does not
/// even start (`STATUS_ENTRYPOINT_NOT_FOUND`). This is the approach Tauri
/// documents for testing on Windows; the app binary's manifest is unchanged.
fn embed_windows_manifest() {
    let manifest =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("windows-app-manifest.xml");
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
}

/// The request recorder (ADR-024) is for controlled integration runs only:
/// a build with the feature must go to its own target directory, named
/// `recorder`, so it never replaces `target/release/sotyware` (which
/// `tauri build` packages).
fn request_recorder_guard() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_REQUEST_RECORDER");
    if std::env::var_os("CARGO_FEATURE_REQUEST_RECORDER").is_none() {
        return;
    }
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default());
    let separate = out
        .ancestors()
        .any(|p| p.file_name().is_some_and(|n| n == "recorder"));
    if !separate {
        eprintln!(
            "error: the request-recorder feature needs its own target directory: \
             build with --target-dir target/recorder (ADR-024)"
        );
        std::process::exit(1);
    }
}

/// A test-profile build (ADR-027) must not replace `target/release/sotyware`
/// either: its own target directory, named `test-profile` (or `recorder`,
/// which implies the feature).
fn test_profile_guard() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_TEST_PROFILE");
    if std::env::var_os("CARGO_FEATURE_TEST_PROFILE").is_none() {
        return;
    }
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default());
    let separate = out.ancestors().any(|p| {
        p.file_name()
            .is_some_and(|n| n == "test-profile" || n == "recorder")
    });
    if !separate {
        eprintln!(
            "error: the test-profile feature needs its own target directory: \
             build with --target-dir target/test-profile (ADR-027)"
        );
        std::process::exit(1);
    }
}
