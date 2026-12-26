use crate::i18n::Language;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque},
    fs, io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn places() -> Vec<(PathBuf, &'static str, &'static str)> {
    [
        (dirs::desktop_dir(), "desktop", "desktop"),
        (dirs::download_dir(), "downloads", "download"),
        (dirs::document_dir(), "documents", "document"),
        (dirs::picture_dir(), "pictures", "picture"),
        (dirs::audio_dir(), "music", "music"),
        (dirs::video_dir(), "videos", "video"),
    ]
    .into_iter()
    .filter_map(|(p, name, icon)| Some((p?, name, icon)))
    .collect()
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub language: Language,
    pub pins: Vec<PathBuf>,
    pub stars: Vec<PathBuf>,
    pub recent: Vec<PathBuf>,
    pub servers: Vec<String>,
    pub hidden: bool,
    pub compact: bool,
    pub dark: bool,
    pub sidebar_collapsed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::default(),
            pins: places()
                .into_iter()
                .map(|p| p.0)
                .filter(|p| p.is_dir())
                .collect(),
            stars: vec![],
            recent: vec![],
            servers: vec![],
            hidden: false,
            compact: false,
            dark: false,
            sidebar_collapsed: false,
        }
    }
}

impl Settings {
    fn file() -> Result<PathBuf> {
        Ok(dirs::config_dir()
            .ok_or("errSettings")?
            .join("FileExp")
            .join("settings.json"))
    }

    pub fn load() -> Self {
        Self::file()
            .ok()
            .and_then(|p| fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let file = Self::file()?;
        fs::create_dir_all(file.parent().unwrap())?;
        let temp = file.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&temp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(temp, file)?;
        Ok(())
    }

    pub fn remap(&mut self, old: &Path, new: Option<&Path>) {
        for list in [&mut self.pins, &mut self.stars, &mut self.recent] {
            list.retain_mut(|p| {
                if let Ok(rest) = p.strip_prefix(old) {
                    let Some(dest) = new else { return false };
                    *p = if rest.as_os_str().is_empty() {
                        dest.to_owned()
                    } else {
                        dest.join(rest)
                    };
                }
                true
            });
        }
    }
}

#[derive(Serialize)]
struct Entry {
    path: PathBuf,
    parent: Option<PathBuf>,
    name: String,
    dir: bool,
    link: bool,
    ext: String,
    size: Option<u64>,
    modified: u64,
    icon: &'static str,
}

pub fn file_icon(ext: &str, name: &str) -> &'static str {
    match ext {
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" => "image",
        "heic" | "svg" | "tiff" | "avif" => "photo",
        "mp4" | "m4v" | "mov" | "mkv" | "avi" | "webm" => "film",
        "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" => "audio",
        "doc" | "docx" | "odt" | "rtf" | "pages" => "word",
        "xlsx" | "xls" | "ods" | "csv" | "numbers" => "sheet",
        "pptx" | "ppt" | "key" => "slides",
        "zip" | "tar" | "rar" | "7z" | "gz" | "xz" | "bz2" => "zip",
        "pdf" => "pdf",
        "dmg" | "iso" | "pkg" | "exe" | "msi" => "package",
        "rs" | "toml" | "html" | "js" | "css" | "sh" | "py" | "ts" | "json" | "xml" | "cpp"
        | "h" | "go" | "yaml" => "code",
        "txt" | "md" | "log" => "text",
        _ if name == "Makefile" => "code",
        _ => "file",
    }
}

fn entry(path: PathBuf, known: &[(PathBuf, &'static str, &'static str)]) -> Option<Entry> {
    let name = path.file_name()?.to_str()?.to_owned();
    let meta = path.symlink_metadata().ok()?;
    let link = meta.is_symlink();
    let dir = meta.is_dir() || (link && path.is_dir());
    let ext = if dir {
        String::new()
    } else {
        path.extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
    };
    let icon = if dir {
        known.iter().find(|p| p.0 == path).map_or("folder", |p| p.2)
    } else {
        file_icon(&ext, &name)
    };
    Some(Entry {
        parent: path.parent().map(Path::to_owned),
        path,
        name,
        dir,
        link,
        ext,
        icon,
        size: (!dir).then(|| meta.len()),
        modified: meta
            .modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    })
}

// Sum logical file lengths, including hidden files. Search filters and search
// result limits do not apply here. Never descend through directory symlinks.
pub fn folder_size(path: &Path, cancelled: impl Fn() -> bool) -> Result<Value> {
    if !path.is_absolute() || path.parent().is_none() {
        return Err("errDrive".into());
    }
    if !path.symlink_metadata()?.is_dir() {
        return Err("errFolderSize".into());
    }
    let mut pending = vec![path.to_owned()];
    let (mut size, mut files, mut folders, mut skipped) = (0_u64, 0_u64, 0_u64, 0_u64);
    while let Some(dir) = pending.pop() {
        if cancelled() {
            return Ok(Value::Null);
        }
        let children = match fs::read_dir(&dir) {
            Ok(children) => children,
            Err(error) if dir == path => return Err(error.into()),
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        for item in children {
            if cancelled() {
                return Ok(Value::Null);
            }
            let Ok(entry) = item else {
                skipped += 1;
                continue;
            };
            let Ok(meta) = entry.metadata() else {
                skipped += 1;
                continue;
            };
            if meta.is_dir() {
                folders += 1;
                pending.push(entry.path());
            } else if meta.is_file() {
                size = size.checked_add(meta.len()).ok_or("errTooLarge")?;
                files += 1;
            }
        }
    }
    Ok(json!({"size":size,"files":files,"folders":folders,"skipped":skipped}))
}

pub fn resolve(s: &str) -> Result<PathBuf> {
    let s = s.trim_matches('"');
    let path = if s == "~" || s.starts_with("~/") {
        dirs::home_dir()
            .ok_or("errHome")?
            .join(s.get(2..).unwrap_or(""))
    } else {
        PathBuf::from(s)
    };
    if !path.is_absolute() {
        return Err("errFullPath".into());
    }
    Ok(std::path::absolute(path)?)
}

pub fn volumes(home: &Path) -> Vec<Value> {
    #[cfg(windows)]
    let roots = ('A'..='Z')
        .map(|c| PathBuf::from(format!("{c}:\\")))
        .filter(|p| p.is_dir())
        .collect::<Vec<_>>();
    #[cfg(target_os = "linux")]
    let roots = crate::linux::volume_roots();
    #[cfg(target_os = "macos")]
    let roots = vec![PathBuf::from("/")];
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    let roots = {
        let mut roots = vec![PathBuf::from("/")];
        let base = "/mnt";
        for f in fs::read_dir(base).into_iter().flatten().flatten() {
            if f.path().is_dir() && !f.path().is_symlink() {
                roots.push(f.path());
            }
        }
        roots
    };
    let drives = roots
        .into_iter()
        .map(|root| {
            let target = if cfg!(target_os = "macos") && root == Path::new("/") {
                home
            } else {
                &root
            };
            let name = if root == Path::new("/") {
                if cfg!(target_os = "macos") {
                    "Macintosh HD".into()
                } else {
                    "/".into()
                }
            } else {
                root.file_name()
                    .unwrap_or(root.as_os_str())
                    .to_string_lossy()
            };
            let name_key =
                (root == Path::new("/") && !cfg!(target_os = "macos")).then_some("fileSystem");
            json!({"path":root,"name":name,"nameKey":name_key,"dir":true,"icon":"drive",
               "free":fs2::available_space(target).ok(),"total":fs2::total_space(target).ok()})
        })
        .collect::<Vec<_>>();
    #[cfg(target_os = "macos")]
    let drives = drives
        .into_iter()
        .chain(crate::network::volumes())
        .collect();
    drives
}

// Breadth first, without descending into aliases or traversing a symlink cycle.
fn walk(
    roots: Vec<PathBuf>,
    deep: bool,
    hidden: bool,
    query: &str,
    images: bool,
) -> Result<(Vec<Entry>, bool, usize)> {
    let known = places();
    let mut queue = VecDeque::from(roots);
    let mut visited = HashSet::new();
    let mut result = vec![];
    let mut count = 0;
    let mut skipped = 0;
    let strict = queue.len() == 1;
    while let Some(dir) = queue.pop_front() {
        if !visited.insert(dir.clone()) {
            continue;
        }
        let children = match fs::read_dir(dir) {
            Ok(items) => items,
            Err(e) if strict && visited.len() == 1 => return Err(e.into()),
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        for item in children {
            let Ok(item) = item else {
                skipped += 1;
                continue;
            };
            let name = item.file_name();
            if !hidden && name.as_encoded_bytes().starts_with(b".") {
                continue;
            }
            #[cfg(windows)]
            if !hidden {
                use std::os::windows::fs::MetadataExt;
                if item.metadata().is_ok_and(|m| m.file_attributes() & 2 != 0) {
                    continue;
                }
            }
            count += 1;
            if deep && (count > 100_000 || result.len() >= 2000) {
                return Ok((result, true, skipped));
            }
            if deep && item.file_type().is_ok_and(|t| t.is_dir()) {
                queue.push_back(item.path());
            }
            if !query.is_empty() && !name.to_string_lossy().to_lowercase().contains(query) {
                continue;
            }
            let Some(e) = entry(item.path(), &known) else {
                skipped += 1;
                continue;
            };
            if !images || e.icon == "image" {
                result.push(e);
            }
        }
    }
    Ok((result, false, skipped))
}

pub fn list(s: &Settings, location: &str, search: &str) -> Result<Value> {
    let known = places();
    let home = dirs::home_dir().ok_or("errHome")?;
    let query = search.trim().to_lowercase();
    let mut crumbs = vec![];
    let mut path = location.to_owned();
    let mut parent = None;
    let (mut items, limit, skipped) = match location {
        "@home" if query.is_empty() => {
            let mut recent = s
                .recent
                .iter()
                .filter_map(|p| entry(p.clone(), &known))
                .collect::<Vec<_>>();
            let mut files = walk(s.pins.clone(), false, s.hidden, "", false)
                .unwrap_or_default()
                .0;
            files.retain(|e| !e.dir && !s.recent.contains(&e.path));
            files.sort_by_key(|e| std::cmp::Reverse(e.modified));
            recent.extend(files);
            recent.truncate(30);
            (recent, false, 0)
        }
        "@home" => walk(s.pins.clone(), true, s.hidden, &query, false)?,
        "@stars" => (
            s.stars
                .iter()
                .filter_map(|p| entry(p.clone(), &known))
                .filter(|e| e.name.to_lowercase().contains(&query))
                .collect(),
            false,
            0,
        ),
        "@gallery" => {
            let roots = [
                dirs::picture_dir(),
                dirs::download_dir(),
                dirs::desktop_dir(),
            ]
            .into_iter()
            .flatten()
            .filter(|p| p.is_dir())
            .collect();
            walk(roots, true, s.hidden, &query, true)?
        }
        #[cfg(target_os = "macos")]
        "@network" => (vec![], false, 0),
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        "@devices" => (vec![], false, 0),
        "@pc" if query.is_empty() => (vec![], false, 0),
        "@pc" => walk(vec![home.clone()], true, s.hidden, &query, false)?,
        _ => {
            let dir = resolve(location)?;
            path = dir.to_string_lossy().into_owned();
            parent = dir.parent().map(Path::to_owned);
            crumbs = dir
                .ancestors()
                .map(|p| {
                    json!({"path":p,
                "name":p.file_name().unwrap_or(p.as_os_str()).to_string_lossy()})
                })
                .collect();
            crumbs.reverse();
            walk(vec![dir], !query.is_empty(), s.hidden, &query, false)?
        }
    };
    if location == "@gallery" {
        items.sort_by_key(|e| std::cmp::Reverse(e.modified));
    }
    let places = known
        .iter()
        .map(|(p, n, i)| json!({"path":p,"nameKey":n,"icon":i,"dir":true}))
        .collect::<Vec<_>>();
    let pins = s.pins.iter().map(|p| places.iter().find(|v|v["path"]==p.to_string_lossy().as_ref())
        .cloned().unwrap_or_else(||json!({"path":p,"name":p.file_name().unwrap_or(p.as_os_str()).to_string_lossy(),"icon":"folder","dir":true})))
        .collect::<Vec<_>>();
    Ok(
        json!({"path":path,"parent":parent,"items":items,"home":home,"crumbs":crumbs,
              "pins":pins,"places":places,"drives":volumes(&home),"settings":s,"limit":limit,"skipped":skipped}),
    )
}

pub fn friendly(e: &(dyn std::error::Error + 'static)) -> String {
    if let Some(e) = e.downcast_ref::<io::Error>() {
        return match e.kind() {
            io::ErrorKind::AlreadyExists => "errExists".into(),
            io::ErrorKind::NotFound => "errMissing".into(),
            io::ErrorKind::PermissionDenied => "errDenied".into(),
            io::ErrorKind::NotADirectory => "errDirectory".into(),
            io::ErrorKind::CrossesDevices => "errVolume".into(),
            _ => e.to_string(),
        };
    }
    e.to_string()
}
