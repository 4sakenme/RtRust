use crate::hardware::HardwareProfile;
use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tracing::{debug, info};

#[allow(dead_code)]
pub struct PrefixManager {
    pub prefix_dir: PathBuf,
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
}

impl PrefixManager {
    /// Initializes standard XDG paths for data and configuration.
    pub fn new() -> Result<Self> {
        let base_data = dirs::data_local_dir()
            .context("Could not determine local data directory")?
            .join("rtrust");

        let base_config = dirs::config_dir()
            .context("Could not determine configuration directory")?
            .join("rtrust");

        let prefix_dir = base_data.join("prefix");

        fs::create_dir_all(&base_data)?;
        fs::create_dir_all(&base_config)?;
        fs::create_dir_all(&prefix_dir)?;

        Ok(Self {
            prefix_dir,
            config_dir: base_config,
            data_dir: base_data,
        })
    }

    /// Resolves the Wine executable: respects $WINE env var, bundled RtRust runner (./runners/wine),
    /// local RtRust runtime (~/.local/share/rtrust/runtime/wine), or detects system Wine from PATH.
    pub fn get_wine_binary() -> PathBuf {
        if let Ok(wine_env) = std::env::var("WINE") {
            if !wine_env.trim().is_empty() {
                let p = PathBuf::from(wine_env.trim());
                if p.exists() {
                    info!("Using Wine binary from $WINE: {:?}", p);
                    return p;
                }
            }
        }

        // 1. Check local project bundled runners directory: ./runners/wine/bin/wine
        if let Ok(cwd) = std::env::current_dir() {
            let proj_wine = cwd.join("runners/wine/bin/wine");
            if proj_wine.exists() {
                info!("Using bundled RtRust Wine runner from project: {:?}", proj_wine);
                return proj_wine;
            }
        }

        if let Ok(exe) = std::env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                let exe_wine = exe_dir.join("runners/wine/bin/wine");
                if exe_wine.exists() {
                    info!("Using bundled RtRust Wine runner from exe directory: {:?}", exe_wine);
                    return exe_wine;
                }
            }
        }

        // 2. Check user data runtime directory: ~/.local/share/rtrust/runtime/wine/bin/wine
        if let Some(home) = dirs::home_dir() {
            let local_wine = home.join(".local/share/rtrust/runtime/wine/bin/wine");
            if local_wine.exists() {
                info!("Using local RtRust Wine runtime: {:?}", local_wine);
                return local_wine;
            }

            // 3. Check Vinegar Kombucha Wine runner (~/.var/app/org.vinegarhq.Vinegar/data/vinegar/kombucha*/bin/wine)
            let kombucha_dir = home.join(".var/app/org.vinegarhq.Vinegar/data/vinegar");
            let kombucha_link = kombucha_dir.join("kombucha/bin/wine");
            if kombucha_link.exists() {
                info!("Using Vinegar Kombucha Wine runner: {:?}", kombucha_link);
                return kombucha_link;
            }
            if let Ok(entries) = fs::read_dir(&kombucha_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() && path.file_name().map_or(false, |n| n.to_string_lossy().starts_with("kombucha")) {
                        let candidate = path.join("bin/wine");
                        if candidate.exists() {
                            info!("Using Vinegar Kombucha Wine runner: {:?}", candidate);
                            return candidate;
                        }
                    }
                }
            }
        }

        // 4. Fallback to system Wine in PATH
        if let Ok(output) = Command::new("which").arg("wine").output() {
            if output.status.success() {
                let path_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if !path_str.is_empty() {
                    let p = PathBuf::from(path_str);
                    if p.exists() {
                        info!("Using system Wine binary from PATH: {:?}", p);
                        return p;
                    }
                }
            }
        }

        PathBuf::from("wine")
    }

    /// Sets up environment variables (WINESERVER, WINELOADER, LD_LIBRARY_PATH) for bundled Wine runners.
    pub fn setup_wine_env(cmd: &mut Command, wine_bin: &Path) {
        if let Some(wine_dir) = wine_bin.parent().and_then(|p| p.parent()) {
            let wineserver = wine_dir.join("bin").join("wineserver");
            if wineserver.exists() {
                cmd.env("WINESERVER", wineserver);
            }
            let wine64 = wine_dir.join("bin").join("wine64");
            if wine64.exists() {
                cmd.env("WINELOADER", wine_bin);
            }
            let lib_dir = wine_dir.join("lib");
            if lib_dir.exists() {
                let current_ld = std::env::var("LD_LIBRARY_PATH").unwrap_or_default();
                let new_ld = if current_ld.is_empty() {
                    lib_dir.display().to_string()
                } else {
                    format!("{}:{}", lib_dir.display(), current_ld)
                };
                cmd.env("LD_LIBRARY_PATH", new_ld);
            }
        }
    }

    /// Resolves the Roblox Plugins directory inside the Wine prefix or native Windows user directory.
    pub fn plugins_dir(&self) -> PathBuf {
        #[cfg(target_os = "windows")]
        {
            if let Some(local_app) = dirs::data_local_dir() {
                let dir = local_app.join("Roblox").join("Plugins");
                let _ = fs::create_dir_all(&dir);
                return dir;
            }
            return PathBuf::from("Plugins");
        }

        #[cfg(not(target_os = "windows"))]
        {
            let users_dir = self.prefix_dir.join("drive_c/users");
            let mut target_user = "steamuser".to_string();

            if let Ok(entries) = fs::read_dir(&users_dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name != "Public" && name != "Default" && !name.is_empty() {
                        target_user = name;
                        break;
                    }
                }
            }

            let dir = users_dir
                .join(target_user)
                .join("AppData/Local/Roblox/Plugins");
            let _ = fs::create_dir_all(&dir);
            dir
        }
    }

    /// Opens the Studio Plugins folder using default file manager.
    pub fn open_plugins_folder(&self) -> Result<PathBuf> {
        let dir = self.plugins_dir();
        fs::create_dir_all(&dir)?;
        Self::open_folder_native(&dir);
        Ok(dir)
    }

    /// Opens the Wine prefix root folder (or App Config folder on Windows).
    pub fn open_prefix_folder(&self) -> Result<PathBuf> {
        #[cfg(target_os = "windows")]
        {
            fs::create_dir_all(&self.config_dir)?;
            Self::open_folder_native(&self.config_dir);
            Ok(self.config_dir.clone())
        }
        #[cfg(not(target_os = "windows"))]
        {
            fs::create_dir_all(&self.prefix_dir)?;
            Self::open_folder_native(&self.prefix_dir);
            Ok(self.prefix_dir.clone())
        }
    }

    /// Opens the folder containing the latest Studio installation and ClientSettings.
    pub fn open_studio_folder(&self) -> Result<PathBuf> {
        #[cfg(target_os = "windows")]
        {
            if let Some(exe) = crate::installer::Installer::find_existing_studio_windows() {
                if let Some(dir) = exe.parent() {
                    Self::open_folder_native(dir);
                    return Ok(dir.to_path_buf());
                }
            }
        }

        let versions_dir = self.versions_dir();
        fs::create_dir_all(&versions_dir)?;

        let mut target_dir = versions_dir.clone();
        if let Ok(entries) = fs::read_dir(&versions_dir) {
            let mut subdirs: Vec<_> = entries
                .flatten()
                .filter(|e| e.path().is_dir())
                .map(|e| e.path())
                .collect();
            subdirs.sort();
            if let Some(last) = subdirs.last() {
                target_dir = last.clone();
            }
        }

        Self::open_folder_native(&target_dir);
        Ok(target_dir)
    }

    /// Helper to open a directory using system file manager (explorer on Windows, xdg-open on Linux).
    pub fn open_folder_native(dir: &Path) {
        #[cfg(target_os = "windows")]
        {
            let _ = Command::new("explorer").arg(dir).spawn();
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = Command::new("xdg-open").arg(dir).spawn();
        }
    }

    /// Copies one or more plugin files into the Roblox Plugins directory.
    pub fn import_plugins(&self, files: &[PathBuf]) -> Result<usize> {
        let target_dir = self.plugins_dir();
        fs::create_dir_all(&target_dir)?;

        let mut count = 0;
        for file in files {
            if let Some(file_name) = file.file_name() {
                let dest = target_dir.join(file_name);
                fs::copy(file, &dest)?;
                info!("Imported plugin to {:?}", dest);
                count += 1;
            }
        }

        Ok(count)
    }

    /// Prepares the Wine prefix and applies Wayland camera fixes & DLL overrides.
    #[allow(dead_code)]
    pub fn setup_prefix(&self, mouse_warp: &str) -> Result<()> {
        #[cfg(target_os = "windows")]
        {
            let _ = mouse_warp;
            Ok(())
        }

        #[cfg(not(target_os = "windows"))]
        {
            info!("Ensuring Wine prefix at {:?}", self.prefix_dir);

            // Apply Wine registry tweaks for camera handling (Wayland fix)
            self.apply_mouse_settings(mouse_warp)?;

            // Configure DLL overrides to ensure mock WebView2 is loaded
            self.apply_dll_overrides()?;

            Ok(())
        }
    }

    /// Sets DirectInput & X11 Driver options to eliminate Wayland mouse camera jumping.
    pub fn apply_mouse_settings(&self, mouse_warp: &str) -> Result<()> {
        let wine_bin = Self::get_wine_binary();
        info!("Configuring Wine mouse registry (MouseWarpOverride={}, X11 Driver grab settings)", mouse_warp);
        let _ = Command::new(&wine_bin)
            .env("WINEPREFIX", &self.prefix_dir)
            .env("WINEDEBUG", "-all")
            .args([
                "reg",
                "add",
                "HKCU\\Software\\Wine\\DirectInput",
                "/v",
                "MouseWarpOverride",
                "/t",
                "REG_SZ",
                "/d",
                mouse_warp,
                "/f",
            ])
            .status();

        // X11 driver cursor grab and Wayland window focus settings
        let x11_tweaks = [
            ("GrabPointer", "Y"),
            ("UseCapture", "Y"),
            ("GrabFullscreen", "Y"),
            ("UseTakeFocus", "N"),
            ("Decorated", "Y"),
            ("Managed", "Y"),
            ("ShowSysMenu", "N"),
        ];

        for (key, val) in x11_tweaks {
            let _ = Command::new(&wine_bin)
                .env("WINEPREFIX", &self.prefix_dir)
                .env("WINEDEBUG", "-all")
                .args([
                    "reg",
                    "add",
                    "HKCU\\Software\\Wine\\X11 Driver",
                    "/v",
                    key,
                    "/t",
                    "REG_SZ",
                    "/d",
                    val,
                    "/f",
                ])
                .status();
        }

        Ok(())
    }

    /// Overrides `WebView2Loader` and native runtime DLLs for maximum compatibility.
    #[allow(dead_code)]
    fn apply_dll_overrides(&self) -> Result<()> {
        let wine_bin = Self::get_wine_binary();
        debug!("Configuring Wine DLL overrides");
        for dll in &[
            "WebView2Loader",
            "concrt140",
            "msvcp140",
            "msvcp140_1",
            "msvcp140_2",
            "ucrtbase",
            "vccorlib140",
            "vcruntime140",
            "vcruntime140_1",
        ] {
            let _ = Command::new(&wine_bin)
                .env("WINEPREFIX", &self.prefix_dir)
                .args([
                    "reg",
                    "add",
                    "HKCU\\Software\\Wine\\DllOverrides",
                    "/v",
                    dll,
                    "/t",
                    "REG_SZ",
                    "/d",
                    "native,builtin",
                    "/f",
                ])
                .status();
        }

        Ok(())
    }

    /// Ensures real DXVK DLLs (`d3d11.dll`, `dxgi.dll`, `d3d10core.dll`, `d3d9.dll`)
    /// are installed in the Wine prefix `system32` instead of slow WineD3D stubs.
    pub fn ensure_dxvk_installed(&self) -> Result<bool> {
        #[cfg(target_os = "windows")]
        {
            return Ok(false);
        }

        #[cfg(not(target_os = "windows"))]
        {
            let sys32 = self.prefix_dir.join("drive_c/windows/system32");
            let marker = self.data_dir.join("dxvk_installed");
            let target_d3d11 = sys32.join("d3d11.dll");
            let already_dxvk = marker.exists()
                && fs::metadata(&target_d3d11)
                    .map(|m| m.len() > 1_500_000)
                    .unwrap_or(false);
            if already_dxvk {
                return Ok(true);
            }

            let mut candidates: Vec<PathBuf> = vec![
                self.data_dir.join("dxvk/x64"),
                PathBuf::from("/usr/share/dxvk/x64"),
            ];
            if let Some(home) = dirs::home_dir() {
                let vinegar_versions = home.join(".var/app/org.vinegarhq.Vinegar/data/vinegar/versions");
                if let Ok(entries) = fs::read_dir(&vinegar_versions) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.is_dir() {
                            candidates.push(p);
                        }
                    }
                }
            }

            let src_dir = candidates.into_iter().find(|dir| {
                let d11 = dir.join("d3d11.dll");
                let dxgi = dir.join("dxgi.dll");
                fs::metadata(&d11).map(|m| m.len() > 1_500_000).unwrap_or(false)
                    && fs::metadata(&dxgi).map(|m| m.len() > 1_000_000).unwrap_or(false)
            });

            let Some(src_dir) = src_dir else {
                return Ok(false);
            };

            fs::create_dir_all(&sys32)?;
            for dll in ["d3d11.dll", "dxgi.dll", "d3d10core.dll", "d3d9.dll"] {
                let src = src_dir.join(dll);
                if src.exists() {
                    let dst = sys32.join(dll);
                    fs::copy(&src, &dst)?;
                }
            }

            let wine_bin = Self::get_wine_binary();
            for dll in ["d3d11", "dxgi", "d3d10core", "d3d9"] {
                let _ = Command::new(&wine_bin)
                    .env("WINEPREFIX", &self.prefix_dir)
                    .env("WINEDEBUG", "-all")
                    .args([
                        "reg",
                        "add",
                        "HKCU\\Software\\Wine\\DllOverrides",
                        "/v",
                        dll,
                        "/t",
                        "REG_SZ",
                        "/d",
                        "native,builtin",
                        "/f",
                    ])
                    .status();
            }

            let _ = fs::write(&marker, format!("source={}\n", src_dir.display()));
            info!("Installed DXVK DLLs from {:?} into Wine prefix", src_dir);
            Ok(true)
        }
    }

    /// Generates optimized `dxvk.conf` file based on hardware profile and VRAM limits.
    pub fn write_dxvk_config(
        &self,
        studio_dir: &Path,
        profile: &HardwareProfile,
        max_vram_mb: u32,
        target_fps: u32,
    ) -> Result<()> {
        let threads = profile.recommended_dxvk_compiler_threads().clamp(1, 4);
        let tess_factor = if profile.is_integrated_gpu { 1 } else { 4 };
        let mut config_content = format!(
            "# Generated by rtrust hardware profiler\n\
             dxvk.numCompilerThreads = {}\n\
             dxvk.enableAsync = true\n\
             dxvk.gpl = true\n\
             dxvk.useRawSsbo = true\n\
             d3d11.relaxedBarriers = true\n\
             d3d11.cachedDynamicResources = a\n\
             d3d11.maxTessFactor = {}\n\
             d3d11.syncInterval = 0\n\
             dxgi.syncInterval = 0\n\
             dxvk.tearFree = False\n\
             dxvk.hud = 0\n",
            threads, tess_factor
        );

        if target_fps > 0 {
            config_content.push_str(&format!("dxvk.maxFrameRate = {}\n", target_fps));
        }

        if max_vram_mb >= 2048 {
            config_content.push_str(&format!(
                "dxgi.maxDeviceMemory = {}\n\
                 dxgi.maxSharedMemory = {}\n",
                max_vram_mb,
                max_vram_mb / 2
            ));
        }

        let target_path = studio_dir.join("dxvk.conf");
        fs::write(&target_path, config_content)?;
        info!("Wrote optimized DXVK configuration to {:?}", target_path);

        Ok(())
    }

    /// Returns the directory where Studio versions are stored.
    pub fn versions_dir(&self) -> PathBuf {
        #[cfg(target_os = "windows")]
        {
            if let Some(local_app) = dirs::data_local_dir() {
                let dir = local_app.join("Roblox").join("Versions");
                if dir.exists() {
                    return dir;
                }
            }
        }
        self.data_dir.join("versions")
    }
}
