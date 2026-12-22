use anyhow::{anyhow, Context, Result};
use std::path::PathBuf;
use std::process::Command;

/// Creates a real Desktop shortcut (`.lnk` on Windows, `.desktop` on Linux) pointing to `SigmaLauncher.exe`,
/// using `CREATE_NO_WINDOW` so zero black CMD/PowerShell window ever appears!
/// If `instance_name` is `Some(name)`, creates a shortcut that directly launches that instance (`--launch "<name>"`).
pub fn create_desktop_shortcut(instance_name: Option<&str>) -> Result<PathBuf> {
    let exe_path = std::env::current_exe().context("Uygulama dosya yolu alinamadi")?;
    let desktop_dir = directories::UserDirs::new()
        .and_then(|u| u.desktop_dir().map(|p| p.to_path_buf()))
        .or_else(|| {
            std::env::var("USERPROFILE")
                .ok()
                .map(|p| PathBuf::from(p).join("Desktop"))
        })
        .ok_or_else(|| anyhow!("Masaustu klasoru bulunamadi"))?;

    std::fs::create_dir_all(&desktop_dir)?;

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let shortcut_title = match instance_name {
            Some(inst) => format!("{} - SigmaLauncher", sanitize_shortcut_name(inst)),
            None => "SigmaLauncher".to_string(),
        };
        let lnk_path = desktop_dir.join(format!("{}.lnk", shortcut_title));

        let args_str = match instance_name {
            Some(inst) => format!("--launch \"{}\"", inst.replace('"', "")),
            None => String::new(),
        };

        let work_dir = exe_path
            .parent()
            .unwrap_or(&desktop_dir)
            .to_string_lossy()
            .replace('\'', "''");
        let lnk_escaped = lnk_path.to_string_lossy().replace('\'', "''");
        let exe_escaped = exe_path.to_string_lossy().replace('\'', "''");
        let args_escaped = args_str.replace('\'', "''");

        let ps_script = format!(
            "$ws = New-Object -ComObject WScript.Shell; \
             $s = $ws.CreateShortcut('{lnk}'); \
             $s.TargetPath = '{exe}'; \
             $s.Arguments = '{args}'; \
             $s.WorkingDirectory = '{wd}'; \
             $s.IconLocation = '{exe},0'; \
             $s.Description = 'SigmaLauncher v0.0.1-alpha'; \
             $s.Save()",
            lnk = lnk_escaped,
            exe = exe_escaped,
            args = args_escaped,
            wd = work_dir
        );

        let status = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &ps_script,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .context("Kisayol olusturma komutu calistirilamadi")?;

        if !status.success() || !lnk_path.exists() {
            return Err(anyhow!("Masaustu kisayolu olusturulamadi"));
        }
        return Ok(lnk_path);
    }

    #[cfg(not(target_os = "windows"))]
    {
        let shortcut_title = match instance_name {
            Some(inst) => format!("SigmaLauncher-{}", sanitize_shortcut_name(inst)),
            None => "SigmaLauncher".to_string(),
        };
        let desktop_file = desktop_dir.join(format!("{}.desktop", shortcut_title));
        let exec_cmd = match instance_name {
            Some(inst) => format!("\"{}\" --launch \"{}\"", exe_path.display(), inst),
            None => format!("\"{}\"", exe_path.display()),
        };
        let content = format!(
            "[Desktop Entry]\nType=Application\nName={}\nExec={}\nTerminal=false\nCategories=Game;\n",
            shortcut_title, exec_cmd
        );
        std::fs::write(&desktop_file, content)?;
        Ok(desktop_file)
    }
}

fn sanitize_shortcut_name(s: &str) -> String {
    let invalid = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    s.chars()
        .map(|c| if invalid.contains(&c) { '_' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}
