//! Which Guild Wars 2 files a backup keeps (ADR-065), and where the game is
//! installed. Pure rules, no I/O, so every one is unit-tested.
//!
//! Three folders, each the first component of the keys backed up from it:
//!
//! - `install`: the game's folder. The add-on loaders and ReShade files at
//!   its top (`d3d11.dll`, `dxgi.dll`, `*_chainload.dll`,
//!   `addonLoader.dll`, `*.ini`), `addons/` and `reshade-shaders/`, and
//!   the two files very old arcdps installs put in `bin64/`. Never the
//!   game itself (`Gw2.dat`, `Gw2-64.exe`, `bin64/`'s other files).
//! - `documents`: `Documents/Guild Wars 2`: `addons/` (Blish HUD, arcdps'
//!   mechanics), `InputBinds/` and `Screens/` when chosen.
//! - `appdata`: `%APPDATA%/Guild Wars 2`: the graphics settings when
//!   chosen; never `Local.dat`, which holds the saved login.
//!
//! Everywhere: add-on updaters' leftovers (`*.dll_0`, `*.dll_update`,
//! `*.old_0`), temporary files, logs, crash dumps, arcdps' combat logs,
//! Nexus' `Temp/` and the add-ons' shared download cache `addons/common/`
//! are skipped. Names compare without case, as Windows does.

/// The game's executable, in its install folder.
pub const EXECUTABLE: &str = "Gw2-64.exe";
/// The folder the game keeps in Documents and in `%APPDATA%`.
pub const GAME_FOLDER: &str = "Guild Wars 2";

/// The names of the three folders (the keys' first component).
pub const INSTALL: &str = "install";
pub const DOCUMENTS: &str = "documents";
pub const APPDATA: &str = "appdata";

/// The optional parts of a Guild Wars 2 backup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// `Documents/Guild Wars 2/InputBinds`.
    pub keybinds: bool,
    /// `%APPDATA%/Guild Wars 2/GFXSettings.*.xml`.
    pub graphics: bool,
    /// `Documents/Guild Wars 2/Screens`.
    pub screenshots: bool,
}

/// Files never kept, wherever they are (lowercase names).
fn skipped_file(name: &str) -> bool {
    name.contains(".dll_")
        || name.contains(".old_")
        || name.ends_with(".tmp")
        || name.ends_with(".log")
        || name.ends_with(".dmp")
        || name == "local.dat"
}

/// Folders never entered, wherever they are (lowercase names).
fn skipped_dir(name: &str) -> bool {
    matches!(name, "logs" | "arcdps.cbtlogs")
}

/// Whether the file or folder `rel` (`/`-separated, relative to the folder
/// named `root`) is backed up; for a folder, whether it is entered.
pub fn included(options: Options, root: &str, rel: &str, is_dir: bool) -> bool {
    let lower = rel.to_lowercase();
    let parts: Vec<&str> = lower.split('/').filter(|p| !p.is_empty()).collect();
    let Some(&name) = parts.last() else {
        return false;
    };
    if is_dir && skipped_dir(name) || !is_dir && skipped_file(name) {
        return false;
    }
    match root {
        INSTALL => install(&parts, is_dir),
        DOCUMENTS => match parts.first().copied() {
            Some("addons") => parts.len() > 1 || is_dir,
            Some("inputbinds") => options.keybinds && (parts.len() > 1 || is_dir),
            Some("screens") => options.screenshots && (parts.len() > 1 || is_dir),
            _ => false,
        },
        APPDATA => {
            options.graphics
                && !is_dir
                && parts.len() == 1
                && name.starts_with("gfxsettings.")
                && name.ends_with(".xml")
        }
        _ => false,
    }
}

fn install(parts: &[&str], is_dir: bool) -> bool {
    match parts {
        [name] if is_dir => matches!(*name, "addons" | "reshade-shaders" | "bin64"),
        [name] => {
            matches!(
                *name,
                "d3d11.dll" | "dxgi.dll" | "d3d9.dll" | "addonloader.dll"
            ) || name.ends_with("_chainload.dll")
                || name.ends_with(".ini")
        }
        ["bin64", name] => !is_dir && matches!(*name, "d3d9.dll" | "arcdps.ini"),
        ["bin64", ..] => false,
        ["addons", "common", ..] => false,
        ["addons", "nexus", "temp", ..] => false,
        ["addons" | "reshade-shaders", ..] => true,
        _ => false,
    }
}

/// The install folder named by the registry's `Path` value (the full path
/// of `Gw2-64.exe`), if it names that file.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn install_from_registry(value: &str) -> Option<String> {
    let value = value.trim().trim_matches('"');
    let cut = value.rfind(['\\', '/'])?;
    let (dir, file) = (&value[..cut], &value[cut + 1..]);
    (file.eq_ignore_ascii_case(EXECUTABLE) && !dir.is_empty()).then(|| dir.to_owned())
}

/// Whether `process` (a file name, as the window in front reports it) is
/// the game.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn is_game(process: &str) -> bool {
    process.eq_ignore_ascii_case(EXECUTABLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Options = Options {
        keybinds: true,
        graphics: true,
        screenshots: true,
    };
    const NONE: Options = Options {
        keybinds: false,
        graphics: false,
        screenshots: false,
    };

    fn file(root: &str, rel: &str) -> bool {
        included(ALL, root, rel, false)
    }
    fn dir(root: &str, rel: &str) -> bool {
        included(ALL, root, rel, true)
    }

    #[test]
    fn the_install_folder_keeps_loaders_and_addons_never_the_game() {
        for f in [
            "d3d11.dll",
            "D3D11.DLL",
            "dxgi.dll",
            "d3d11_chainload.dll",
            "addonLoader.dll",
            "ReShade.ini",
            "MyPreset.ini",
            "bin64/d3d9.dll",
            "bin64/arcdps.ini",
            "addons/arcdps/arcdps.ini",
            "addons/arcdps.dll",
            "addons/Nexus/Settings.json",
            "addons/Nexus/AddonConfig.json",
            "addons/reffect/packs/a.json",
            "addons/Taimi/pathing/x.taco",
            "reshade-shaders/Shaders/a.fx",
        ] {
            assert!(file(INSTALL, f), "{f} should be kept");
        }
        for f in [
            "Gw2.dat",
            "Gw2-64.exe",
            "THIRDPARTYSOFTWAREREADME.txt",
            "Crash.dmp",
            "debug.log",
            "d3d11.dll.old_0",
            "Gw2.tmp",
            "bin64/CoherentUI64.dll",
            "addons/Pin_Point.dll_0",
            "addons/arcdps/arcdps.dll_update",
            "addons/logs/nexus.log",
            "addons/common/cache.bin",
            "addons/Nexus/Temp/download.zip",
            "addons/Nexus/Nexus.log",
        ] {
            assert!(!file(INSTALL, f), "{f} should be skipped");
        }
        for d in [
            "addons",
            "Addons",
            "bin64",
            "reshade-shaders",
            "addons/Nexus",
        ] {
            assert!(dir(INSTALL, d), "{d} should be entered");
        }
        for d in [
            "bin64/cef",
            "Screens",
            "addons/logs",
            "addons/common",
            "addons/Nexus/Temp",
        ] {
            assert!(!dir(INSTALL, d), "{d} should not be entered");
        }
    }

    #[test]
    fn documents_keep_addons_and_the_chosen_parts() {
        assert!(file(DOCUMENTS, "addons/blishhud/settings.json"));
        assert!(file(DOCUMENTS, "addons/arcdps/arcdps.mechanics/a.csv"));
        assert!(dir(DOCUMENTS, "addons/blishhud/markers"));
        assert!(!dir(DOCUMENTS, "addons/arcdps/arcdps.cbtlogs"));
        assert!(!file(DOCUMENTS, "addons/blishhud/logs/blishhud.1.log"));
        assert!(file(DOCUMENTS, "InputBinds/soty.xml"));
        assert!(file(DOCUMENTS, "Screens/gw001.jpg"));
        assert!(!file(DOCUMENTS, "addons"));
        assert!(!file(DOCUMENTS, "readme.txt"));
        assert!(!dir(DOCUMENTS, "Music"));

        assert!(!included(NONE, DOCUMENTS, "InputBinds", true));
        assert!(!included(NONE, DOCUMENTS, "InputBinds/soty.xml", false));
        assert!(!included(NONE, DOCUMENTS, "Screens/gw001.jpg", false));
        assert!(included(
            NONE,
            DOCUMENTS,
            "addons/blishhud/settings.json",
            false
        ));
    }

    #[test]
    fn appdata_keeps_only_the_graphics_settings_never_the_login() {
        assert!(file(APPDATA, "GFXSettings.Gw2-64.exe.xml"));
        assert!(!file(APPDATA, "Local.dat"));
        assert!(!file(APPDATA, "other.xml"));
        assert!(!dir(APPDATA, "cache"));
        assert!(!file(APPDATA, "sub/GFXSettings.Gw2-64.exe.xml"));
        assert!(!included(
            NONE,
            APPDATA,
            "GFXSettings.Gw2-64.exe.xml",
            false
        ));
    }

    #[test]
    fn unknown_roots_and_empty_paths_keep_nothing() {
        assert!(!file("blishhud", "settings.json"));
        assert!(!file(INSTALL, ""));
        assert!(!dir(INSTALL, "/"));
    }

    #[test]
    fn the_registry_value_names_the_install_folder() {
        assert_eq!(
            install_from_registry(r"D:\Program Files\Guild Wars 2\Gw2-64.exe").as_deref(),
            Some(r"D:\Program Files\Guild Wars 2")
        );
        assert_eq!(
            install_from_registry(r#""C:\Games\GW2\gw2-64.EXE""#).as_deref(),
            Some(r"C:\Games\GW2")
        );
        assert_eq!(install_from_registry(r"C:\Temp\Gw2.exe"), None);
        assert_eq!(install_from_registry("Gw2-64.exe"), None);
        assert_eq!(install_from_registry(""), None);
    }

    #[test]
    fn the_game_is_recognised_by_its_file_name() {
        assert!(is_game("Gw2-64.exe"));
        assert!(is_game("GW2-64.EXE"));
        assert!(!is_game("Gw2.exe"));
        assert!(!is_game(""));
    }
}
