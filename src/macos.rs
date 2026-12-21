use crate::catalog::Result;
use base64::prelude::*;
use objc2::{AnyThread, MainThreadMarker, available, rc::autoreleasepool, runtime::ProtocolObject};
use objc2_app_kit::{
    NSImage, NSModalResponseCancel, NSModalResponseOK, NSOpenPanel, NSPasteboard, NSWorkspace,
};
use objc2_foundation::{NSArray, NSFileManager, NSString, NSURL, ns_string};
use serde_json::{Value, json};
use std::{path::Path, process::Command};

pub fn copy_path(path: &str, clipboard: &NSPasteboard) -> Result<Value> {
    if !Path::new(path).is_absolute() {
        return Err("Нет пути для копирования.".into());
    }
    let text = NSString::from_str(path);
    let items = NSArray::from_slice(&[ProtocolObject::from_ref(&*text)]);
    clipboard.clearContents();
    if !clipboard.writeObjects(&items) {
        return Err("Не удалось скопировать путь.".into());
    }
    Ok(Value::Null)
}

fn check_file(file: &Path) -> Result<()> {
    if !file.is_absolute() || !file.metadata()?.is_file() {
        return Err("Выберите обычный файл.".into());
    }
    Ok(())
}

fn app_icon(workspace: &NSWorkspace, path: &NSString) -> Option<String> {
    // Only send a small representation to WebKit, even for high-resolution bundles.
    let icon = workspace.iconForFile(path);
    let rep = icon.representations().iter()
        .filter(|r| (16..=64).contains(&r.pixelsWide()) && (16..=64).contains(&r.pixelsHigh()))
        .min_by_key(|r| r.pixelsWide().abs_diff(48))?;
    let image = NSImage::initWithSize(NSImage::alloc(), rep.size());
    image.addRepresentation(&rep);
    Some(BASE64_STANDARD.encode(image.TIFFRepresentation()?.to_vec()))
}

pub fn applications(file: &Path) -> Result<Value> {
    check_file(file)?;
    if !available!(macos = 12.0) {
        return Ok(json!([]));
    }
    autoreleasepool(|_| {
        let url = NSURL::from_file_path(file).ok_or("Недопустимый путь к файлу.")?;
        let workspace = NSWorkspace::sharedWorkspace();
        let default = workspace.URLForApplicationToOpenURL(&url);
        let manager = NSFileManager::defaultManager();
        let mut apps = Vec::new();
        for app in workspace.URLsForApplicationsToOpenURL(&url).iter() {
            let Some(path) = app.path() else { continue };
            let name = manager.displayNameAtPath(&path).to_string();
            apps.push(json!({
                "name": name.trim_end_matches(".app"),
                "path": path.to_string(),
                "icon": app_icon(&workspace, &path),
                "isDefault": default.as_ref() == Some(&app),
            }));
        }
        Ok(Value::Array(apps))
    })
}

// NSOpenPanel must run on the main thread. Cancellation is a normal result.
pub fn choose_application() -> Result<Value> {
    let main = MainThreadMarker::new().ok_or("Не удалось открыть окно выбора программы.")?;
    let panel = NSOpenPanel::openPanel(main);
    panel.setMessage(Some(ns_string!("Выберите программу для открытия файла")));
    panel.setPrompt(Some(ns_string!("Открыть")));
    panel.setDirectoryURL(NSURL::from_directory_path("/Applications").as_deref());
    #[allow(deprecated)] // Also supported before macOS 11.
    panel.setAllowedFileTypes(Some(&NSArray::from_slice(&[ns_string!("app")])));
    match panel.runModal() {
        result if result == NSModalResponseCancel => Ok(Value::Null),
        result if result == NSModalResponseOK => {
            let path = panel
                .URL()
                .and_then(|url| url.path())
                .ok_or("Нет пути к программе.")?;
            Ok(json!(path.to_string()))
        }
        _ => Err("Не удалось открыть окно выбора программы.".into()),
    }
}

pub fn terminal(folder: &Path) -> Result<Value> {
    if !folder.is_absolute() || !folder.metadata()?.is_dir() {
        return Err("Выберите папку для открытия в Терминале.".into());
    }
    let status = Command::new("/usr/bin/open")
        .args(["-b", "com.apple.Terminal"])
        .arg(folder)
        .status()?;
    if !status.success() {
        return Err("Не удалось открыть папку в Терминале.".into());
    }
    Ok(Value::Null)
}

pub fn open_with(file: &Path, app: &Path) -> Result<()> {
    check_file(file)?;
    if !app.is_absolute()
        || !app.extension().is_some_and(|s| s.eq_ignore_ascii_case("app"))
        || !app.is_dir()
    {
        return Err("Выберите установленную программу (.app).".into());
    }
    let status = Command::new("/usr/bin/open")
        .arg("-a")
        .arg(app)
        .arg(file)
        .status()?;
    if !status.success() {
        return Err("Не удалось открыть файл в выбранной программе.".into());
    }
    Ok(())
}
