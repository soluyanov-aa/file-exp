use crate::{catalog::Result, i18n::Language};
use gtk::{AppChooserDialog, Clipboard, DialogFlags, ResponseType, gdk, gio, prelude::*};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

fn check_file(path: &Path) -> Result<()> {
    if !path.is_absolute() || !path.metadata()?.is_file() {
        return Err("errFile".into());
    }
    Ok(())
}

// The GTK chooser and clipboard must be called on the window thread.
pub fn choose_application(
    parent: &gtk::ApplicationWindow,
    path: &Path,
    language: Language,
) -> Result<Value> {
    check_file(path)?;
    let dialog = AppChooserDialog::new(
        Some(parent),
        DialogFlags::MODAL | DialogFlags::DESTROY_WITH_PARENT,
        &gio::File::for_path(path),
    );
    dialog.set_title(language.text("openWithTitle"));
    dialog.set_heading(language.text("chooseApp"));
    let response = dialog.run();
    let app = dialog.app_info();
    dialog.close();
    if response != ResponseType::Ok {
        return Ok(Value::Null);
    }
    let id = app.and_then(|app| app.id()).ok_or("errPicker")?;
    Ok(json!(id.as_str()))
}

pub fn open_with(file: &Path, id: &str) -> Result<()> {
    check_file(file)?;
    // Only use installed launchers. Never treat a WebView string as a command.
    let app = gio::AppInfo::all()
        .into_iter()
        .find(|app| app.id().as_deref() == Some(id))
        .ok_or("errOpenWith")?;
    app.launch(&[gio::File::for_path(file)], None::<&gio::AppLaunchContext>)
        .map_err(|_| "errOpenWith")?;
    Ok(())
}

pub fn copy_path(path: &str) -> Result<Value> {
    if !Path::new(path).is_absolute() {
        return Err("errNoPath".into());
    }
    let clipboard = Clipboard::get(&gdk::SELECTION_CLIPBOARD);
    clipboard.set_text(path);
    clipboard.store();
    Ok(Value::Null)
}

pub fn terminal(folder: &Path) -> Result<Value> {
    if !folder.is_absolute() || !folder.metadata()?.is_dir() {
        return Err("errTerminalFolder".into());
    }
    for launcher in ["/usr/bin/xdg-terminal-exec", "/usr/bin/x-terminal-emulator"] {
        // Use the child's working directory so no path is interpreted by a shell.
        if let Ok(mut child) = Command::new(launcher).current_dir(folder).spawn() {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(Value::Null);
        }
    }
    Err("errTerminal".into())
}

pub fn volume_roots() -> Vec<PathBuf> {
    let mounts = std::fs::read("/proc/self/mountinfo").unwrap_or_default();
    mount_paths(&mounts)
}

fn mount_paths(mounts: &[u8]) -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/")];
    // Only the mount point must be representable in the WebView. A non-UTF-8
    // source name elsewhere in mountinfo must not hide the other drives.
    for line in mounts.split(|&b| b == b'\n') {
        let Some(field) = line
            .split(|&b| b == b' ')
            .nth(4)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
        else {
            continue;
        };
        if !["/media/", "/run/media/", "/mnt/"]
            .iter()
            .any(|base| field.starts_with(base))
            && field != "/mnt"
        {
            continue;
        }
        let path = PathBuf::from(
            field
                .replace("\\040", " ")
                .replace("\\011", "\t")
                .replace("\\012", "\n")
                .replace("\\134", "\\"),
        );
        if !roots.contains(&path) {
            roots.push(path);
        }
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_list_uses_mountpoints_and_preserves_escaped_characters() {
        let mounts = br"1 0 0:1 / / rw
2 1 0:2 / /proc rw
3 1 0:3 / /media/user/USB\040Drive rw
4 1 0:4 / /run/media/user/Data rw
5 1 0:5 / /mnt/backup rw
6 1 0:5 / /mnt/backup rw";
        assert_eq!(
            mount_paths(mounts),
            [
                "/",
                "/media/user/USB Drive",
                "/run/media/user/Data",
                "/mnt/backup"
            ]
            .map(PathBuf::from)
        );
    }

    #[test]
    fn invalid_mount_names_do_not_hide_other_drives() {
        let mounts = b"1 0 0:1 / /mnt/bad\xff rw\n2 0 0:2 / /media/A\xc2\xa0B\\134040 rw - ext4 /dev/\xff rw";
        assert_eq!(
            mount_paths(mounts),
            ["/", "/media/A\u{a0}B\\040"].map(PathBuf::from)
        );
    }

    #[test]
    fn rejects_invalid_launch_targets() {
        assert!(terminal(Path::new(".")).is_err());
        assert!(terminal(Path::new("/etc/os-release")).is_err());
        assert!(open_with(Path::new("/"), "app.desktop").is_err());
        assert!(open_with(Path::new("/etc/os-release"), "/bin/sh").is_err());
    }
}
