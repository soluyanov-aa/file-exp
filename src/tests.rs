use crate::{
    actions::{self, Request},
    catalog::{self, Settings},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "file-exp-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn req(op: &str, path: &Path, name: &str) -> Request {
    Request {
        op: op.into(),
        path: path.to_str().unwrap().into(),
        name: name.into(),
        ..Default::default()
    }
}

#[test]
fn rejects_empty_and_escaping_names() {
    let sandbox = Sandbox::new();
    let mut settings = Settings::default();
    for invalid in ["", " ", "..", ".", "../other", "x/y", "x\\y", "a\0b"] {
        assert!(actions::apply(&mut settings, req("new", &sandbox.0, invalid)).is_err());
    }
}

#[test]
fn create_and_rename_never_replace_files() {
    let sandbox = Sandbox::new();
    let mut s = Settings::default();
    let file = sandbox.0.join("новый.txt");
    let existing = sandbox.0.join("старый.txt");
    fs::write(&existing, "ценные данные").unwrap();
    actions::apply(&mut s, req("new", &sandbox.0, "новый.txt")).unwrap();
    assert!(actions::apply(&mut s, req("new", &sandbox.0, "старый.txt")).is_err());
    assert!(actions::apply(&mut s, req("rename", &file, "старый.txt")).is_err());
    assert!(file.exists());
    assert_eq!(fs::read_to_string(existing).unwrap(), "ценные данные");
}

#[test]
fn moving_folder_updates_pins_and_favorites() {
    let sandbox = Sandbox::new();
    let src = sandbox.0.join("folder");
    let dst = sandbox.0.join("target");
    let mut s = Settings::default();
    for name in ["folder", "target"] {
        let mut r = req("new", &sandbox.0, name);
        r.flag = true;
        actions::apply(&mut s, r).unwrap();
    }
    fs::write(src.join("file"), "test").unwrap();
    s.pins.push(src.clone());
    s.stars.push(src.join("file"));
    let mut r = req("paste", &dst, "");
    r.flag = true;
    r.paths.push(src.clone());
    actions::apply(&mut s, r).unwrap();
    assert!(!src.exists());
    assert_eq!(s.pins.last(), Some(&dst.join("folder")));
    assert_eq!(s.stars[0], dst.join("folder/file"));
    assert_eq!(fs::read_to_string(&s.stars[0]).unwrap(), "test");
}

#[test]
fn copy_tree_preserves_data_and_refuses_cycles() {
    let sandbox = Sandbox::new();
    let src = sandbox.0.join("docs");
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::write(src.join("sub/a.txt"), "abc").unwrap();
    let mut s = Settings::default();
    let mut r = req("paste", &src.join("sub"), "");
    r.paths.push(src.clone());
    assert!(actions::apply(&mut s, r).is_err());
    for name in ["docs — копия", "docs — копия (2)"] {
        let mut r = req("paste", &sandbox.0, "");
        r.paths.push(src.clone());
        actions::apply(&mut s, r).unwrap();
        assert_eq!(
            fs::read_to_string(sandbox.0.join(name).join("sub/a.txt")).unwrap(),
            "abc"
        );
    }
}

#[test]
fn recursive_search_respects_hidden_and_links() {
    let sandbox = Sandbox::new();
    let root = &sandbox.0;
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(root.join("sub/Обзор.txt"), "Пример").unwrap();
    fs::write(root.join(".обзор"), "").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root, root.join("sub/loop")).unwrap();
    let mut s = Settings::default();
    for expected in [1, 2] {
        let v = catalog::list(&s, root.to_str().unwrap(), "ОБЗОР").unwrap();
        assert_eq!(v["items"].as_array().unwrap().len(), expected);
        assert_eq!(v["limit"], false);
        s.hidden = true;
    }
}

#[test]
fn previews_images_and_text() {
    let sandbox = Sandbox::new();
    let file = sandbox.0.join("preview.txt");
    fs::write(&file, "Привет").unwrap();
    assert_eq!(actions::preview(&req("text", &file, "")).unwrap(), "Привет");
    let img = sandbox.0.join("image.png");
    image::RgbImage::new(40, 20).save(&img).unwrap();
    assert!(
        actions::preview(&req("thumb", &img, ""))
            .unwrap()
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,")
    );
}

#[test]
fn folder_size_includes_nested_and_hidden_files() {
    let sandbox = Sandbox::new();
    let dir = &sandbox.0;
    fs::create_dir_all(dir.join("Фото/2026")).unwrap();
    fs::write(dir.join(".hidden"), b"abcd").unwrap();
    fs::write(dir.join("Фото/2026/a.jpg"), vec![1; 2048]).unwrap();
    fs::write(dir.join("empty"), b"").unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir, dir.join("Фото/loop")).unwrap();
        std::os::unix::fs::symlink(dir.join(".hidden"), dir.join("alias")).unwrap();
    }
    let stats = catalog::folder_size(dir, || false).unwrap();
    assert_eq!(
        stats,
        serde_json::json!({"size":2052,"files":3,"folders":2,"skipped":0})
    );
}

#[test]
fn folder_size_distinguishes_empty_missing_and_unmeasured() {
    let sandbox = Sandbox::new();
    let dir = sandbox.0.join("empty");
    fs::create_dir(&dir).unwrap();
    let contents = catalog::list(&Settings::default(), sandbox.0.to_str().unwrap(), "").unwrap();
    assert!(contents["items"][0]["size"].is_null());
    let stats = catalog::folder_size(&dir, || false).unwrap();
    assert_eq!(stats["size"], 0);
    assert_eq!(stats["skipped"], 0);
    assert!(catalog::folder_size(&dir.join("missing"), || false).is_err());
    #[cfg(unix)]
    {
        let link = sandbox.0.join("link");
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        assert!(catalog::folder_size(&link, || false).is_err());
    }
}

#[test]
fn cancelled_folder_size_never_returns_a_partial_total() {
    let sandbox = Sandbox::new();
    fs::write(sandbox.0.join("one"), "first").unwrap();
    fs::write(sandbox.0.join("two"), "second").unwrap();
    let checks = AtomicUsize::new(0);
    let result = catalog::folder_size(&sandbox.0, || checks.fetch_add(1, Ordering::Relaxed) >= 2);
    assert!(result.unwrap().is_null());
}

#[test]
fn sidebar_default_and_saved_preference_are_compatible() {
    let mut settings: Settings = serde_json::from_str(r#"{"dark":true}"#).unwrap();
    assert!(!settings.sidebar_collapsed);
    let mut change = req("sidebar", Path::new(""), "");
    change.flag = true;
    actions::apply(&mut settings, change).unwrap();
    let restored: Settings =
        serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
    assert!(restored.sidebar_collapsed && restored.dark);
}

#[cfg(target_os = "macos")]
#[test]
fn copy_path_writes_plain_text_and_skips_virtual_locations() {
    use objc2_app_kit::NSPasteboard;
    use objc2_foundation::ns_string;

    let clipboard = NSPasteboard::pasteboardWithUniqueName();
    let path = "/Документы/Папка & '1'/Файл \"2\".txt";
    crate::macos::copy_path(path, &clipboard).unwrap();
    for invalid in ["", "@home", "relative"] {
        assert!(crate::macos::copy_path(invalid, &clipboard).is_err());
    }
    let text = clipboard.stringForType(ns_string!("public.utf8-plain-text"));
    // SAFETY: releaseGlobally takes no arguments and only releases this private pasteboard.
    unsafe {
        let _: () = objc2::msg_send![&*clipboard, releaseGlobally];
    }
    assert_eq!(text.unwrap().to_string(), path);
}

#[cfg(target_os = "macos")]
#[test]
fn terminal_rejects_files_and_missing_folders() {
    let sandbox = Sandbox::new();
    let file = sandbox.0.join("тест с пробелами.txt");
    fs::write(&file, "test").unwrap();
    assert!(crate::macos::terminal(&file).is_err());
    assert!(crate::macos::terminal(&sandbox.0.join("missing")).is_err());
    assert!(crate::macos::terminal(Path::new(".")).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn open_with_rejects_invalid_targets_without_changing_recent() {
    let sandbox = Sandbox::new();
    let file = sandbox.0.join("текст '1' & 2.txt");
    fs::write(&file, "test").unwrap();
    let mut s = Settings::default();
    s.recent.push(sandbox.0.join("existing.txt"));
    let before = s.recent.clone();
    for r in [
        req("openWith", &file, "relative.app"),
        req("openWith", &file, sandbox.0.to_str().unwrap()),
        req("openWith", &file, "/missing.app"),
        req("openWith", &sandbox.0, "/System/Applications/TextEdit.app"),
    ] {
        assert!(actions::apply(&mut s, r).is_err());
        assert_eq!(s.recent, before);
    }
    assert!(crate::macos::applications(&sandbox.0).is_err());
    let apps = crate::macos::applications(&file).unwrap();
    for app in apps.as_array().unwrap() {
        assert!(Path::new(app["path"].as_str().unwrap()).is_absolute());
        assert!(!app["name"].as_str().unwrap().is_empty());
    }
}

#[test]
fn language_setting_round_trips_and_preserves_older_settings() {
    use crate::i18n::Language;
    let mut s: Settings = serde_json::from_str(r#"{"dark":true}"#).unwrap();
    assert_eq!(s.language, Language::Russian);
    for code in ["en", "zh-CN", "ru"] {
        actions::apply(&mut s, req("language", Path::new(""), code)).unwrap();
        s = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        assert_eq!(s.language.code(), code);
        assert!(s.dark);
    }
    let unknown: Settings = serde_json::from_str(r#"{"language":"xx","hidden":true}"#).unwrap();
    assert_eq!(unknown.language, Language::Russian);
    assert!(unknown.hidden);
    assert!(actions::apply(&mut s, req("language", Path::new(""), "xx")).is_err());
}

#[test]
fn languages_have_matching_messages_and_placeholders() {
    use crate::i18n::MESSAGES;
    let ru = MESSAGES["ru"].as_object().unwrap();
    for code in ["en", "zh-CN"] {
        let messages = MESSAGES[code].as_object().unwrap();
        assert_eq!(messages.len(), ru.len());
        for (key, original) in ru {
            let text = messages[key].as_str().unwrap();
            assert!(!text.trim().is_empty(), "{code}: {key}");
            for marker in ["{0}", "{1}"] {
                assert_eq!(
                    original.as_str().unwrap().matches(marker).count(),
                    text.matches(marker).count(),
                    "{code}: {key}"
                );
            }
        }
    }
}

#[test]
fn localized_copy_names_preserve_the_original_file_name() {
    let dir = Sandbox::new();
    let file = dir.0.join("Документ.txt");
    fs::write(&file, "test").unwrap();
    let mut s = Settings::default();
    for (code, suffix) in [("en", "Copy"), ("zh-CN", "副本")] {
        actions::apply(&mut s, req("language", Path::new(""), code)).unwrap();
        let mut paste = req("paste", &dir.0, "");
        paste.paths.push(file.clone());
        actions::apply(&mut s, paste).unwrap();
        assert!(dir.0.join(format!("Документ — {suffix}.txt")).is_file());
    }
    assert!(file.is_file());
}
