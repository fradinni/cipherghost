//! User-level cleanup and AppImage self-removal for the uninstaller.

use crate::paths;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

fn xdg_base(var: &str, home: &Path, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(fallback))
}

/// Files and directories created for the current user by CipherGhost.
pub fn user_data_paths() -> Vec<PathBuf> {
    let home = paths::home_dir();
    let cg_home = paths::cg_home();
    let config_base = paths::config_base();
    let data_base = xdg_base("XDG_DATA_HOME", &home, ".local/share");
    let cache_base = xdg_base("XDG_CACHE_HOME", &home, ".cache");
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut push = |p: PathBuf| {
        if !paths.contains(&p) {
            paths.push(p);
        }
    };
    push(cg_home);
    push(home.join(".cyberghost"));
    push(paths::config_dir());
    push(paths::autostart_file());
    push(config_base.join("io.github.fradinni.cipherghost"));
    push(data_base.join(paths::APP_DIR_NAME));
    push(data_base.join("io.github.fradinni.cipherghost"));
    push(cache_base.join(paths::APP_DIR_NAME));
    push(cache_base.join("io.github.fradinni.cipherghost"));
    paths
}

fn remove_path(path: &Path) -> Result<bool, String> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("Cannot inspect {}: {e}", path.display())),
    };
    let result = if meta.file_type().is_symlink() || meta.file_type().is_file() {
        fs::remove_file(path)
    } else if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    result.map_err(|e| format!("Cannot remove {}: {e}", path.display()))?;
    Ok(true)
}

/// Removes the given user files and directories, never following a symbolic link.
pub fn cleanup_paths(paths: &[PathBuf]) -> Result<(), String> {
    let mut errors = Vec::new();
    for path in paths {
        if let Err(e) = remove_path(path) {
            errors.push(e);
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join(" "))
    }
}

/// Removes the autostart entry, an installation integration that must not
/// survive an uninstall even when the user keeps their settings.
pub fn remove_autostart() -> Result<(), String> {
    let file = paths::autostart_file();
    remove_path(&file)?;
    if let Some(dir) = file.parent() {
        // Only removes the directory when CipherGhost's file was its sole entry.
        let _ = fs::remove_dir(dir);
    }
    Ok(())
}

pub fn cleanup_user_data() -> Result<(), String> {
    cleanup_paths(&user_data_paths())?;
    remove_autostart()
}

fn remove_appimage_at(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Err(format!("Cannot remove {}: it is a directory.", path.display())),
        Ok(_) => match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("Cannot remove the AppImage file {}: {e}", path.display())),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Cannot inspect the AppImage file {}: {e}", path.display())),
    }
}

fn remove_appimage_validated(path: &Path, appdir: Option<&OsStr>) -> Result<(), String> {
    let appdir = appdir
        .filter(|d| !d.is_empty())
        .ok_or("Cannot remove the AppImage file: not running from an AppImage.")?;
    if !Path::new(appdir).is_dir() {
        return Err("Cannot remove the AppImage file: its mount directory is missing.".into());
    }
    if !path.is_absolute() {
        return Err("Cannot remove the AppImage file: its path is not absolute.".into());
    }
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("Cannot inspect the AppImage file {}: {e}", path.display())),
    };
    if !meta.file_type().is_file() {
        return Err(format!("Cannot remove {}: it is not a regular file. Delete it manually.", path.display()));
    }
    if meta.uid() != unsafe { libc::geteuid() } {
        return Err(format!("Cannot remove {}: it is owned by another user. Delete it manually.", path.display()));
    }
    if meta.mode() & 0o111 == 0 {
        return Err(format!("Cannot remove {}: it is not an executable file. Delete it manually.", path.display()));
    }
    remove_appimage_at(path)
}

/// Deletes the running AppImage file (the APPIMAGE path set by its runtime),
/// after checking that it is a regular executable file owned by the user.
pub fn remove_appimage() -> Result<(), String> {
    let Some(raw) = std::env::var_os("APPIMAGE") else {
        return Ok(());
    };
    let path = PathBuf::from(raw);
    let appdir = std::env::var_os("APPDIR");
    remove_appimage_validated(&path, appdir.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cipherghost-uninstall-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn removes_app_owned_paths_only() {
        let root = temp_dir("cleanup");
        let home = root.join("home");
        let kept_config = home.join(".config/other/app.conf");
        let kept_data = home.join(".local/share/other/data");
        fs::create_dir_all(kept_config.parent().unwrap()).unwrap();
        fs::create_dir_all(kept_data.parent().unwrap()).unwrap();
        fs::write(&kept_config, "keep").unwrap();
        fs::write(&kept_data, "keep").unwrap();

        let app_paths = [
            home.join(".cyberghost/config.ini"),
            home.join(".config/cipherghost/settings.json"),
            home.join(".config/cipherghost/cache/countries.json"),
            home.join(".config/autostart/cipherghost.desktop"),
            home.join(".local/share/cipherghost/state"),
            home.join(".local/share/io.github.fradinni.cipherghost/state"),
            home.join(".cache/cipherghost/cache"),
            home.join(".cache/io.github.fradinni.cipherghost/cache"),
        ];
        for p in &app_paths {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "app").unwrap();
        }
        let to_remove = vec![
            home.join(".cyberghost"),
            home.join(".config/cipherghost"),
            home.join(".config/autostart/cipherghost.desktop"),
            home.join(".local/share/cipherghost"),
            home.join(".local/share/io.github.fradinni.cipherghost"),
            home.join(".cache/cipherghost"),
            home.join(".cache/io.github.fradinni.cipherghost"),
        ];
        cleanup_paths(&to_remove).unwrap();
        for p in &to_remove {
            assert!(!p.exists() && fs::symlink_metadata(p).is_err(), "{} still exists", p.display());
        }
        assert_eq!(fs::read_to_string(&kept_config).unwrap(), "keep");
        assert_eq!(fs::read_to_string(&kept_data).unwrap(), "keep");
        // Running it again is harmless.
        cleanup_paths(&to_remove).unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn removes_a_symlink_without_following_it() {
        let root = temp_dir("symlink");
        let target = root.join("target");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("keep"), "keep").unwrap();
        let link = root.join("user-data");
        symlink(&target, &link).unwrap();
        cleanup_paths(std::slice::from_ref(&link)).unwrap();
        assert!(fs::symlink_metadata(&link).is_err());
        assert_eq!(fs::read_to_string(target.join("keep")).unwrap(), "keep");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn nested_symlinks_are_not_followed() {
        let root = temp_dir("nested-symlink");
        let target = root.join("target");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("keep"), "keep").unwrap();
        let config = root.join("config/cipherghost");
        fs::create_dir_all(&config).unwrap();
        let link = config.join("nested");
        symlink(&target, &link).unwrap();
        cleanup_paths(std::slice::from_ref(&config)).unwrap();
        assert!(fs::symlink_metadata(&config).is_err());
        assert_eq!(fs::read_to_string(target.join("keep")).unwrap(), "keep");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn removes_the_appimage_file_and_ignores_missing_files() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_dir("appimage");
        let appdir = root.join("mount");
        fs::create_dir_all(&appdir).unwrap();
        let image = root.join("CipherGhost-1.0.0-x86_64.AppImage");
        fs::write(&image, "image").unwrap();
        fs::set_permissions(&image, fs::Permissions::from_mode(0o755)).unwrap();
        remove_appimage_validated(&image, Some(appdir.as_os_str())).unwrap();
        assert!(fs::symlink_metadata(&image).is_err());
        remove_appimage_validated(&image, Some(appdir.as_os_str())).unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn refuses_an_untrusted_appimage_target() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_dir("appimage-check");
        let appdir = root.join("mount");
        fs::create_dir_all(&appdir).unwrap();
        let image = root.join("CipherGhost.AppImage");
        fs::write(&image, "image").unwrap();
        fs::set_permissions(&image, fs::Permissions::from_mode(0o755)).unwrap();

        // Without APPDIR (not running from an AppImage), nothing is deleted.
        assert!(remove_appimage_validated(&image, None).is_err());
        assert!(image.exists());
        // Relative paths and missing mount directories are refused.
        assert!(remove_appimage_validated(Path::new("CipherGhost.AppImage"), Some(appdir.as_os_str())).is_err());
        let missing = root.join("missing");
        assert!(remove_appimage_validated(&image, Some(missing.as_os_str())).is_err());
        assert!(image.exists());
        // A non-executable file is refused.
        fs::set_permissions(&image, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(remove_appimage_validated(&image, Some(appdir.as_os_str())).is_err());
        assert!(image.exists());
        // A symbolic link is refused and its target is kept.
        fs::set_permissions(&image, fs::Permissions::from_mode(0o755)).unwrap();
        let link = root.join("link.AppImage");
        symlink(&image, &link).unwrap();
        assert!(remove_appimage_validated(&link, Some(appdir.as_os_str())).is_err());
        assert!(image.exists());
        assert!(fs::symlink_metadata(&link).is_ok());
        let _ = fs::remove_dir_all(&root);
    }
}
