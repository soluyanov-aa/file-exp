use crate::catalog::{Result, Settings, resolve};
use base64::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read},
    path::{Component, Path, PathBuf},
};

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Request {
    pub id: u64,
    pub op: String,
    pub path: String,
    pub name: String,
    pub paths: Vec<PathBuf>,
    pub flag: bool,
}

fn child(folder: &Path, name: &str) -> Result<PathBuf> {
    let mut parts = Path::new(name).components();
    if name.trim().is_empty()
        || name.contains(['/', '\\', '\0'])
        || !matches!(parts.next(), Some(Component::Normal(_)))
        || parts.next().is_some()
    {
        return Err("errName".into());
    }
    Ok(folder.join(name))
}

#[cfg(unix)]
fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let src = CString::new(from.as_os_str().as_bytes())?;
    let dst = CString::new(to.as_os_str().as_bytes())?;
    // Both strings stay alive throughout the syscall. Never replace an existing entry.
    #[cfg(target_os = "macos")]
    let status = unsafe { libc::renamex_np(src.as_ptr(), dst.as_ptr(), libc::RENAME_EXCL) };
    #[cfg(target_os = "linux")]
    let status = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            src.as_ptr(),
            libc::AT_FDCWD,
            dst.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(windows)]
fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileW(from: *const u16, to: *const u16) -> i32;
    }
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    // MoveFileW fails when a destination already exists.
    if unsafe { MoveFileW(wide(from).as_ptr(), wide(to).as_ptr()) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    let meta = from.symlink_metadata()?;
    if meta.is_symlink() {
        #[cfg(unix)]
        std::os::unix::fs::symlink(fs::read_link(from)?, to)?;
        #[cfg(windows)]
        return Err("errLink".into());
    } else if meta.is_dir() {
        fs::create_dir(to)?;
        for child in fs::read_dir(from)? {
            let item = child?;
            copy_tree(&item.path(), &to.join(item.file_name()))?;
        }
        fs::set_permissions(to, meta.permissions())?;
    } else if meta.is_file() {
        let mut input = fs::File::open(from)?;
        let mut output = fs::File::create_new(to)?;
        io::copy(&mut input, &mut output)?;
        output.set_permissions(meta.permissions())?;
    } else {
        return Err("errSpecial".into());
    }
    Ok(())
}

fn transfer(src: &Path, folder: &Path, moving: bool, copy_suffix: &str) -> Result<PathBuf> {
    let file = src.file_name().ok_or("errRoot")?;
    let mut dest = folder.join(file);
    if moving && dest == src {
        return Ok(dest);
    }
    if src.symlink_metadata()?.is_dir() && folder.canonicalize()?.starts_with(src.canonicalize()?) {
        return Err("errNested".into());
    }
    if moving {
        rename_exclusive(src, &dest)?;
    } else {
        let (stem, ext) = if src.is_dir() {
            (file.to_string_lossy(), String::new())
        } else {
            (
                src.file_stem().unwrap_or(file).to_string_lossy(),
                src.extension()
                    .map(|e| format!(".{}", e.to_string_lossy()))
                    .unwrap_or_default(),
            )
        };
        let mut n = 1;
        while dest.symlink_metadata().is_ok() {
            let suffix = if n == 1 {
                String::new()
            } else {
                format!(" ({n})")
            };
            dest = folder.join(format!("{stem} — {copy_suffix}{suffix}{ext}"));
            n += 1;
        }
        copy_tree(src, &dest)?;
    }
    Ok(dest)
}

pub fn preview(req: &Request) -> Result<Value> {
    let path = resolve(&req.path)?;
    if !path.is_file() {
        return Ok(Value::Null);
    }
    if req.op == "text" {
        let mut bytes = vec![];
        fs::File::open(path)?.take(8192).read_to_end(&mut bytes)?;
        return Ok(text_preview(&bytes));
    }
    if path.metadata()?.len() > 64 * 1024 * 1024 {
        return Ok(Value::Null);
    }
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    thumbnail(reader, if req.flag { 800 } else { 280 })
}

pub fn text_preview(bytes: &[u8]) -> Value {
    let bytes = &bytes[..bytes.len().min(8192)];
    if bytes.contains(&0) {
        return Value::Null;
    }
    json!(String::from_utf8_lossy(bytes))
}

pub fn thumbnail<R: io::BufRead + io::Seek>(
    mut reader: image::ImageReader<R>,
    side: u32,
) -> Result<Value> {
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(160 * 1024 * 1024);
    limits.max_image_width = Some(16000);
    limits.max_image_height = Some(16000);
    reader.limits(limits);
    let mut decoded = reader.into_decoder()?;
    use image::ImageDecoder;
    let orientation = decoded.orientation()?;
    let mut img = image::DynamicImage::from_decoder(decoded)?;
    img.apply_orientation(orientation);
    let mut out = io::Cursor::new(Vec::new());
    if img.width().max(img.height()) > side {
        img = img.thumbnail(side, side);
    }
    img.write_to(&mut out, image::ImageFormat::Png)?;
    Ok(json!(format!(
        "data:image/png;base64,{}",
        BASE64_STANDARD.encode(out.into_inner())
    )))
}

fn record_open(s: &mut Settings, file: PathBuf) {
    s.recent.retain(|p| p != &file);
    s.recent.insert(0, file);
    s.recent.truncate(30);
}

pub fn apply(s: &mut Settings, r: Request) -> Result<Value> {
    let mut changed = vec![];
    match r.op.as_str() {
        "open" => {
            let file = resolve(&r.path)?;
            open::that(&file)?;
            if file.is_file() {
                record_open(s, file);
            }
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        "openWith" => {
            let file = PathBuf::from(r.path);
            #[cfg(target_os = "linux")]
            crate::linux::open_with(&file, &r.name)?;
            #[cfg(target_os = "macos")]
            crate::macos::open_with(&file, r.name.as_ref())?;
            record_open(s, file);
        }
        "pin" | "star" => {
            let path = resolve(&r.path)?;
            let list = if r.op == "pin" {
                &mut s.pins
            } else {
                &mut s.stars
            };
            list.retain(|p| *p != path);
            if r.flag {
                list.push(path)
            }
        }
        #[cfg(target_os = "macos")]
        "server" => {
            let address = crate::network::server_url(&r.path)?.to_string();
            s.servers.retain(|url| url != &address);
            if r.flag {
                s.servers.insert(0, address);
            }
            return Ok(json!(s.servers));
        }
        "language" => {
            let language: crate::i18n::Language = serde_json::from_value(json!(r.name))?;
            if language.code() != r.name {
                return Err("errLanguage".into());
            }
            s.language = language;
        }
        "hidden" => s.hidden = r.flag,
        "dark" => s.dark = r.flag,
        "compact" => s.compact = r.flag,
        "sidebar" => s.sidebar_collapsed = r.flag,
        "new" => {
            let dest = child(&resolve(&r.path)?, &r.name)?;
            if r.flag {
                fs::create_dir(&dest)?
            } else {
                fs::File::create_new(&dest)?;
            }
            changed.push(dest);
        }
        "rename" => {
            let file = resolve(&r.path)?;
            let dest = child(file.parent().ok_or("errParent")?, &r.name)?;
            if file != dest {
                rename_exclusive(&file, &dest)?;
                s.remap(&file, Some(&dest));
            }
            changed.push(dest);
        }
        "paste" => {
            let folder = resolve(&r.path)?;
            for src in r.paths {
                let dest = transfer(&src, &folder, r.flag, s.language.text("copySuffix"))?;
                if r.flag {
                    s.remap(&src, Some(&dest))
                }
                changed.push(dest);
            }
        }
        "trash" => {
            let context = trash::TrashContext::new();
            #[cfg(target_os = "macos")]
            let context = {
                use trash::macos::{DeleteMethod, TrashContextExtMacos};
                let mut context = context;
                context.set_delete_method(DeleteMethod::NsFileManager);
                context
            };
            for path in r.paths {
                if !path.is_absolute()
                    || path.parent().is_none()
                    || Some(&path) == dirs::home_dir().as_ref()
                {
                    return Err("errProtected".into());
                }
                context.delete(&path)?;
                s.remap(&path, None);
            }
        }
        _ => return Err("errCommand".into()),
    }
    Ok(json!(changed))
}
