//! Stop the pad from loading a second graphics stack it never uses.
//!
//! gpui builds its wgpu instance with the Vulkan and GL backends
//! (`gpui-pre-wgpu-0.3.7/src/wgpu_context.rs:444-445`). Where Vulkan works the
//! GL backend still opens EGL, and glvnd then loads every vendor library listed
//! in `/usr/share/glvnd/egl_vendor.d/`. On a Radeon laptop with no NVIDIA GPU
//! that pulls in Mesa's GL driver (LLVM, gallium) and the whole NVIDIA EGL
//! stack: about 58 MB of resident memory and 7 threads for a driver the pad
//! never uses. Pointing glvnd at no EGL vendor library before libEGL
//! initializes avoids all of it; the window still maps through Vulkan.
//!
//! glvnd reads the variable once, when libEGL initializes, so
//! [`hide_unused_egl_vendors`] runs as the first statement of `main`. It stands
//! down when the machine has no Vulkan ICD (the GL fallback must keep working),
//! when the operator already set a glvnd variable, or when `STICKY_PAD_GL=1`
//! asks for the old behavior.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

/// The loader's build-time system config directory. `/etc` on every distro
/// package Sticky Pad ships to.
const SYSCONFDIR: &str = "/etc";

/// Escape hatch that forces the old behavior: keep gpui's GL backend and let
/// glvnd load every EGL vendor as before.
pub const GL_ENV: &str = "STICKY_PAD_GL";

/// glvnd's override naming the EGL vendor libraries to load. When set, glvnd
/// reads only these files and never scans the vendor directories.
pub const EGL_VENDOR_FILES_ENV: &str = "__EGL_VENDOR_LIBRARY_FILENAMES";

/// glvnd's override naming the directories to scan for EGL vendor libraries.
pub const EGL_VENDOR_DIRS_ENV: &str = "__EGL_VENDOR_LIBRARY_DIRS";

/// A path that names no EGL vendor library, so glvnd loads none. It is under a
/// directory that does not exist, which keeps glvnd from finding a manifest
/// even if it ever treats an empty value as unset.
const NO_EGL_VENDORS: &str = "/nonexistent/sticky-pad-no-egl-vendors.json";

/// The Vulkan loader's explicit ICD override, newer name.
pub const VK_DRIVER_FILES_ENV: &str = "VK_DRIVER_FILES";

/// The Vulkan loader's explicit ICD override, deprecated name.
pub const VK_ICD_FILENAMES_ENV: &str = "VK_ICD_FILENAMES";

/// Point glvnd at no EGL vendor library when Vulkan can render instead.
/// Returns whether it did, so a failed window can retry with OpenGL.
///
/// Must run before any other thread or GPU context exists.
pub fn hide_unused_egl_vendors() -> bool {
    let Some(value) = lean_egl_vendor_value(&|key| std::env::var_os(key), Path::new(SYSCONFDIR))
    else {
        return false;
    };
    // Safety: nothing else is running in this process yet. The variable is
    // only read later, when libEGL initializes on the first GPU context,
    // which gpui creates after this call and after its threads start.
    unsafe { std::env::set_var(EGL_VENDOR_FILES_ENV, value) };
    true
}

/// The value to set `__EGL_VENDOR_LIBRARY_FILENAMES` to, or `None` to leave the
/// environment alone.
pub(crate) fn lean_egl_vendor_value(
    get: &impl Fn(&str) -> Option<OsString>,
    sysconf: &Path,
) -> Option<&'static str> {
    if get(GL_ENV).is_some_and(|value| value.to_str() == Some("1")) {
        return None;
    }
    if get(EGL_VENDOR_FILES_ENV).is_some() || get(EGL_VENDOR_DIRS_ENV).is_some() {
        return None;
    }
    if !vulkan_icd_available_with(get, sysconf) {
        return None;
    }
    Some(NO_EGL_VENDORS)
}

/// Whether the Vulkan loader can find at least one driver manifest.
///
/// The loader's own rules decide the answer: an explicit `VK_DRIVER_FILES` or
/// `VK_ICD_FILENAMES` replaces the default search, and otherwise the Linux
/// vendor directories are scanned. A manifest being installed is taken as the
/// signal that Vulkan is present; the loader skips a manifest it cannot load.
fn vulkan_icd_available_with(get: &impl Fn(&str) -> Option<OsString>, sysconf: &Path) -> bool {
    for key in [VK_DRIVER_FILES_ENV, VK_ICD_FILENAMES_ENV] {
        if let Some(value) = get(key) {
            return override_names_a_manifest(value.as_os_str());
        }
    }
    icd_search_dirs(get, sysconf)
        .iter()
        .any(|dir| dir_has_manifest(dir))
}

/// Whether an explicit loader override (a colon-separated list of manifest
/// files and/or directories) names a manifest that exists.
fn override_names_a_manifest(value: &OsStr) -> bool {
    colon_paths(value)
        .iter()
        .any(|path| path.is_file() || dir_has_manifest(path))
}

/// Whether `dir` holds at least one `*.json` driver manifest.
fn dir_has_manifest(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.filter_map(|entry| entry.ok()).any(|entry| {
        let path = entry.path();
        path.extension().is_some_and(|ext| ext == "json") && path.is_file()
    })
}

/// The Vulkan loader's Linux driver search path, each base with
/// `/vulkan/icd.d` applied.
///
/// Source: Vulkan-Loader `docs/LoaderDriverInterface.md`, "Driver Discovery on
/// Linux". The order is preserved for fidelity even though availability only
/// needs membership.
fn icd_search_dirs(get: &impl Fn(&str) -> Option<OsString>, sysconf: &Path) -> Vec<PathBuf> {
    let home = || PathBuf::from(get("HOME").unwrap_or_default());
    let mut bases = Vec::new();

    bases.push(
        non_empty(get("XDG_CONFIG_HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join(".config")),
    );
    bases.extend(search_bases(get("XDG_CONFIG_DIRS"), "/etc/xdg"));
    bases.push(sysconf.to_path_buf());
    bases.push(
        non_empty(get("XDG_DATA_HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join(".local/share")),
    );
    bases.extend(search_bases(
        get("XDG_DATA_DIRS"),
        "/usr/local/share:/usr/share",
    ));

    bases
        .into_iter()
        .map(|base| base.join("vulkan").join("icd.d"))
        .collect()
}

/// A colon-separated search path, using `default` when unset or empty.
fn search_bases(value: Option<OsString>, default: &str) -> Vec<PathBuf> {
    colon_paths(
        non_empty(value)
            .unwrap_or_else(|| OsString::from(default))
            .as_os_str(),
    )
}

/// Split a colon-separated list of paths, dropping empty entries.
fn colon_paths(value: &OsStr) -> Vec<PathBuf> {
    value
        .as_bytes()
        .split(|byte| *byte == b':')
        .filter(|part| !part.is_empty())
        .map(|part| PathBuf::from(OsStr::from_bytes(part)))
        .collect()
}

fn non_empty(value: Option<OsString>) -> Option<OsString> {
    value.filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn env(pairs: Vec<(&'static str, String)>) -> impl Fn(&str) -> Option<OsString> {
        move |key| {
            pairs
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| OsString::from(value))
        }
    }

    fn path_of(dir: &Path) -> String {
        dir.to_str().unwrap().to_owned()
    }

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "sticky-pad-gpu-{}-{name}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Put a driver manifest under `base/vulkan/icd.d/`.
    fn install_icd(base: &Path) {
        let dir = base.join("vulkan").join("icd.d");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("sample_icd.json"), "{}").unwrap();
    }

    #[test]
    fn detects_an_installed_vulkan_icd() {
        let data = temp_dir("icd-present");
        install_icd(&data);
        let sysconf = temp_dir("icd-present-sys");

        let detected =
            vulkan_icd_available_with(&env(vec![("XDG_DATA_DIRS", path_of(&data))]), &sysconf);

        assert!(detected, "an installed ICD manifest must count as Vulkan");
        fs::remove_dir_all(&data).unwrap();
        fs::remove_dir_all(&sysconf).unwrap();
    }

    #[test]
    fn reports_no_vulkan_without_any_icd() {
        let base = temp_dir("icd-absent");
        let sysconf = temp_dir("icd-absent-sys");

        let detected = vulkan_icd_available_with(
            &env(vec![
                ("HOME", path_of(&base)),
                ("XDG_CONFIG_HOME", path_of(&base)),
                ("XDG_CONFIG_DIRS", path_of(&base)),
                ("XDG_DATA_HOME", path_of(&base)),
                ("XDG_DATA_DIRS", path_of(&base)),
            ]),
            &sysconf,
        );

        assert!(!detected, "no manifest anywhere must report no Vulkan");
        fs::remove_dir_all(&base).unwrap();
        fs::remove_dir_all(&sysconf).unwrap();
    }

    #[test]
    fn explicit_loader_override_replaces_the_default_search() {
        let dir = temp_dir("drv-override");
        let manifest = dir.join("driver.json");
        fs::write(&manifest, "{}").unwrap();
        let sysconf = temp_dir("drv-override-sys");

        let present = vulkan_icd_available_with(
            &env(vec![
                ("VK_DRIVER_FILES", path_of(&manifest)),
                ("XDG_DATA_DIRS", path_of(&sysconf)),
            ]),
            &sysconf,
        );
        assert!(present, "a manifest named by the override counts");

        let missing = vulkan_icd_available_with(
            &env(vec![(
                "VK_DRIVER_FILES",
                path_of(&sysconf.join("gone.json")),
            )]),
            &sysconf,
        );
        assert!(!missing, "an override that names nothing reports no Vulkan");

        let deprecated = vulkan_icd_available_with(
            &env(vec![("VK_ICD_FILENAMES", path_of(&manifest))]),
            &sysconf,
        );
        assert!(deprecated, "the deprecated override is still honored");

        fs::remove_dir_all(&dir).unwrap();
        fs::remove_dir_all(&sysconf).unwrap();
    }

    #[test]
    fn search_dirs_follow_the_loader_order_with_xdg_defaults() {
        let dirs = icd_search_dirs(
            &env(vec![("HOME", "/home/me".to_owned())]),
            Path::new("/etc"),
        );

        assert_eq!(
            dirs,
            vec![
                PathBuf::from("/home/me/.config/vulkan/icd.d"),
                PathBuf::from("/etc/xdg/vulkan/icd.d"),
                PathBuf::from("/etc/vulkan/icd.d"),
                PathBuf::from("/home/me/.local/share/vulkan/icd.d"),
                PathBuf::from("/usr/local/share/vulkan/icd.d"),
                PathBuf::from("/usr/share/vulkan/icd.d"),
            ]
        );
    }

    #[test]
    fn escape_hatch_and_user_overrides_stand_down() {
        let data = temp_dir("standdown");
        install_icd(&data);
        let sysconf = temp_dir("standdown-sys");
        let base = path_of(&data);

        let gl = env(vec![
            ("XDG_DATA_DIRS", base.clone()),
            ("STICKY_PAD_GL", "1".to_owned()),
        ]);
        assert_eq!(
            lean_egl_vendor_value(&gl, &sysconf),
            None,
            "STICKY_PAD_GL=1"
        );

        let user_files = env(vec![
            ("XDG_DATA_DIRS", base.clone()),
            (EGL_VENDOR_FILES_ENV, "/mine.json".to_owned()),
        ]);
        assert_eq!(
            lean_egl_vendor_value(&user_files, &sysconf),
            None,
            "an operator value is never overridden"
        );

        let user_dirs = env(vec![
            ("XDG_DATA_DIRS", base.clone()),
            (EGL_VENDOR_DIRS_ENV, "/mine".to_owned()),
        ]);
        assert_eq!(
            lean_egl_vendor_value(&user_dirs, &sysconf),
            None,
            "an operator value is never overridden"
        );

        let lean = env(vec![("XDG_DATA_DIRS", base)]);
        assert_eq!(
            lean_egl_vendor_value(&lean, &sysconf),
            Some(NO_EGL_VENDORS),
            "a Vulkan machine with no override gets the lean value"
        );

        fs::remove_dir_all(&data).unwrap();
        fs::remove_dir_all(&sysconf).unwrap();
    }

    #[test]
    fn no_vulkan_keeps_the_gl_fallback_intact() {
        let base = temp_dir("no-vulkan");
        let sysconf = temp_dir("no-vulkan-sys");

        let lean = env(vec![
            ("HOME", path_of(&base)),
            ("XDG_CONFIG_HOME", path_of(&base)),
            ("XDG_CONFIG_DIRS", path_of(&base)),
            ("XDG_DATA_HOME", path_of(&base)),
            ("XDG_DATA_DIRS", path_of(&base)),
        ]);

        assert_eq!(
            lean_egl_vendor_value(&lean, &sysconf),
            None,
            "without Vulkan the environment must be left alone"
        );

        fs::remove_dir_all(&base).unwrap();
        fs::remove_dir_all(&sysconf).unwrap();
    }
}
