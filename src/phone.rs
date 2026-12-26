//! Read-only USB file access. Paths are scoped to a single connected USB device.
//! Only the worker sees the serial number used to match Apple's USB multiplexor.
use crate::{
    actions::{self, Request},
    catalog::{Result, file_icon},
    devices,
};
use idevice::{
    IdeviceService,
    afc::{AfcClient, opcode::AfcFopenMode},
    house_arrest::HouseArrestClient,
    installation_proxy::InstallationProxyClient,
    provider::UsbmuxdProvider,
    usbmuxd::{Connection, UsbmuxdAddr, UsbmuxdConnection},
};
use mtp_rs::mtp::{ByteRange, MtpDevice, ObjectHandle, Storage, StorageId};
use serde_json::{Value, json};
use std::{io::Write, path::Path, time::Duration};

#[cfg(target_os = "macos")]
mod image_io;
#[cfg(target_os = "macos")]
mod video;

const APPLE: &str = "errIphone";
const ANDROID: &str = "errMtp";
const READ: &str = "errPhoneRead";
const PHOTO_LIMIT: u64 = 32 * 1024 * 1024;

fn photo_icon(ext: &str, name: &str) -> &'static str {
    #[cfg(target_os = "macos")]
    if matches!(ext, "heic" | "heif") {
        return "image";
    }
    file_icon(ext, name)
}

fn valid(part: &str) -> bool {
    !matches!(part, "" | "." | "..") && !part.contains(['/', '\\', '\0'])
}

fn parse(path: &str) -> Result<(&str, Vec<&str>)> {
    let mut parts = path.strip_prefix("@phone:").ok_or(READ)?.split('/');
    let id = parts.next().ok_or(READ)?;
    let parts: Vec<_> = parts.collect();
    if !valid(id) || parts.iter().any(|s| !valid(s)) {
        return Err(READ.into());
    }
    Ok((id, parts))
}

fn entry(name: &str, size: Option<u64>, modified: Option<i64>) -> Value {
    let ext = Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let icon = if size.is_none() {
        "folder"
    } else {
        photo_icon(&ext, name)
    };
    json!({"key":name, "name":name, "dir":size.is_none(), "icon":icon, "ext":ext,
           "size":size, "modified":modified, "phone":true, "videoFrame":size.is_some() && video_format(&ext)})
}

fn folder(key: &str, name: &str) -> Value {
    let mut row = entry(name, None, None);
    row["key"] = json!(key);
    row
}

fn normalize_id(serial: &str) -> String {
    serial.replace('-', "").to_ascii_lowercase()
}

enum Phone {
    Apple(UsbmuxdProvider),
    Android(MtpDevice),
}

impl Phone {
    async fn connect(id: &str) -> Result<Self> {
        let info = nusb::list_devices()
            .await
            .map_err(|_| "errDevices")?
            .find(|dev| devices::usb_id(dev) == id)
            .ok_or("errPhoneGone")?;
        if info.vendor_id() == 0x05ac {
            let serial = normalize_id(info.serial_number().ok_or(APPLE)?);
            let mut mux = UsbmuxdConnection::default().await.map_err(|_| APPLE)?;
            let device = mux
                .get_devices()
                .await
                .map_err(|_| APPLE)?
                .into_iter()
                .find(|d| {
                    d.connection_type == Connection::Usb
                        && !serial.is_empty()
                        && normalize_id(&d.udid) == serial
                })
                .ok_or(APPLE)?;
            return Ok(Self::Apple(
                device.to_provider(UsbmuxdAddr::default(), "FileExp"),
            ));
        }
        if !devices::mtp(&info) {
            return Err(ANDROID.into());
        }
        let usb = info.open().await.map_err(|_| ANDROID)?;
        let device = MtpDevice::builder()
            .open_nusb_device(usb)
            .await
            .map_err(|_| ANDROID)?;
        Ok(Self::Android(device))
    }

    async fn list(&self, parts: &[&str]) -> Result<Vec<Value>> {
        match self {
            Self::Apple(provider) => match parts {
                [] => {
                    let mut afc = AfcClient::connect(provider).await.map_err(|_| APPLE)?;
                    afc.list_dir("/").await.map_err(|_| APPLE)?;
                    let mut media = folder("media", "Media");
                    media["nameKey"] = json!("phoneMedia");
                    let mut apps = folder("apps", "Apps");
                    apps["nameKey"] = json!("phoneApps");
                    Ok(vec![media, apps])
                }
                ["apps"] => shared_apps(provider).await,
                _ => {
                    let (mut afc, path) = apple_folder(provider, parts).await?;
                    let mut rows = vec![];
                    let directory = if path.is_empty() { "/" } else { path.as_str() };
                    for name in afc.list_dir(directory).await.map_err(|_| READ)? {
                        if !valid(&name) {
                            continue;
                        }
                        let Ok(stat) = afc.get_file_info_raw(format!("{path}/{name}")).await else {
                            continue;
                        };
                        let size = match stat.get("st_ifmt").map(String::as_str) {
                            Some("S_IFDIR") => None,
                            Some("S_IFREG") => Some(
                                stat.get("st_size")
                                    .and_then(|s| s.parse().ok())
                                    .ok_or(READ)?,
                            ),
                            _ => continue, // Never follow a link outside the shared directory.
                        };
                        let modified = stat
                            .get("st_mtime")
                            .and_then(|s| s.parse::<i64>().ok())
                            .map(|ns| ns / 1_000_000_000);
                        rows.push(entry(&name, size, modified));
                    }
                    Ok(rows)
                }
            },
            Self::Android(device) => {
                if parts.is_empty() {
                    let stores = device.storages().await.map_err(|_| ANDROID)?;
                    if stores.is_empty() {
                        return Err(ANDROID.into());
                    }
                    return Ok(stores
                        .iter()
                        .map(|s| {
                            let name = &s.info().description;
                            let id = s.id().0.to_string();
                            folder(&id, if name.is_empty() { &id } else { name })
                        })
                        .collect());
                }
                let (storage, parent) = mtp_folder(device, parts).await?;
                let objects = storage.list_objects(parent).await.map_err(|_| ANDROID)?;
                Ok(objects
                    .into_iter()
                    .filter(|o| valid(&o.filename))
                    .map(|o| {
                        let mut row = entry(
                            &o.filename,
                            o.is_file().then_some(o.size),
                            o.modified.and_then(|m| m.to_unix_seconds()),
                        );
                        if let Some(t) = o.modified.filter(|t| t.offset.is_none()) {
                            row["localTime"] =
                                json!([t.year, t.month - 1, t.day, t.hour, t.minute, t.second]);
                        }
                        row
                    })
                    .collect())
            }
        }
    }

    async fn read(&self, parts: &[&str], out: &mut impl Write, limit: u64) -> Result<()> {
        let (&name, parent) = parts.split_last().ok_or(READ)?;
        match self {
            Self::Apple(provider) => {
                let (mut afc, folder) = apple_folder(provider, parent).await?;
                let path = format!("{folder}/{name}");
                read_apple(&mut afc, path, limit, |chunk| {
                    out.write_all(chunk)?;
                    Ok(true)
                })
                .await?;
            }
            Self::Android(device) => {
                let (storage, parent) = mtp_folder(device, parent).await?;
                let object = storage
                    .list_objects(parent)
                    .await
                    .map_err(|_| ANDROID)?
                    .into_iter()
                    .find(|o| o.filename == name && o.is_file())
                    .ok_or(READ)?;
                if object.size > limit {
                    return Err("phoneNoPreview".into());
                }
                let mut stream = storage
                    .download(object.handle, ByteRange::Full)
                    .await
                    .map_err(|_| READ)?;
                let mut left = stream.size();
                if left > limit {
                    return Err("phoneNoPreview".into());
                }
                while let Some(bytes) = stream.next_chunk().await {
                    let bytes = bytes.map_err(|_| READ)?;
                    left = left.checked_sub(bytes.len() as u64).ok_or(READ)?;
                    out.write_all(&bytes)?;
                }
                if left != 0 {
                    return Err(READ.into());
                }
            }
        }
        Ok(())
    }
}

async fn mtp_folder(device: &MtpDevice, parts: &[&str]) -> Result<(Storage, Option<ObjectHandle>)> {
    // MTP object handles can change between sessions. Resolve each path on this device.
    let (store, folders) = parts.split_first().ok_or(READ)?;
    let id = StorageId(store.parse().map_err(|_| READ)?);
    let storage = device.storage(id).await.map_err(|_| ANDROID)?;
    let mut parent = None;
    for name in folders {
        let children = storage.list_objects(parent).await.map_err(|_| ANDROID)?;
        parent = Some(
            children
                .into_iter()
                .find(|o| o.is_folder() && o.filename == *name)
                .ok_or(READ)?
                .handle,
        );
    }
    Ok((storage, parent))
}

async fn shared_apps(provider: &UsbmuxdProvider) -> Result<Vec<Value>> {
    let mut client = InstallationProxyClient::connect(provider)
        .await
        .map_err(|_| APPLE)?;
    let keys = [
        "CFBundleIdentifier",
        "CFBundleDisplayName",
        "CFBundleName",
        "UIFileSharingEnabled",
    ];
    let mut options = plist::Dictionary::new();
    options.insert("ApplicationType".into(), "User".into());
    options.insert(
        "ReturnAttributes".into(),
        plist::Value::Array(keys.map(Into::into).to_vec()),
    );
    let apps = client
        .browse(Some(options.into()))
        .await
        .map_err(|_| APPLE)?;
    Ok(apps
        .iter()
        .filter_map(|app| {
            let d = app.as_dictionary()?;
            let shared = d.get("UIFileSharingEnabled")?;
            if shared.as_boolean() != Some(true)
                && shared.as_signed_integer() != Some(1)
                && !matches!(shared.as_string(), Some("YES" | "true" | "1"))
            {
                return None;
            }
            let id = d.get("CFBundleIdentifier")?.as_string()?;
            let name = d
                .get("CFBundleDisplayName")
                .or_else(|| d.get("CFBundleName"))
                .and_then(|n| n.as_string())
                .unwrap_or(id);
            valid(id).then(|| folder(id, name))
        })
        .collect())
}

async fn apple_folder(provider: &UsbmuxdProvider, parts: &[&str]) -> Result<(AfcClient, String)> {
    let (mut afc, path, rest) = match parts {
        ["media", rest @ ..] => (
            AfcClient::connect(provider).await.map_err(|_| APPLE)?,
            String::new(),
            rest,
        ),
        ["apps", bundle, rest @ ..] => {
            let client = HouseArrestClient::connect(provider)
                .await
                .map_err(|_| APPLE)?;
            let afc = client.vend_documents(*bundle).await.map_err(|_| READ)?;
            (afc, "/Documents".to_owned(), rest)
        }
        _ => return Err(READ.into()),
    };
    let folder = checked_folder(&mut afc, path, rest).await?;
    Ok((afc, folder))
}

async fn checked_folder(afc: &mut AfcClient, mut path: String, rest: &[&str]) -> Result<String> {
    for part in rest {
        path.push('/');
        path.push_str(part);
        let stat = afc.get_file_info_raw(&path).await.map_err(|_| READ)?;
        if stat.get("st_ifmt").map(String::as_str) != Some("S_IFDIR") {
            return Err(READ.into());
        }
    }
    Ok(path)
}

async fn apple_size(afc: &mut AfcClient, path: &str) -> Result<u64> {
    let stat = afc.get_file_info_raw(path).await.map_err(|_| READ)?;
    if stat.get("st_ifmt").map(String::as_str) != Some("S_IFREG") {
        return Err(READ.into());
    }
    stat.get("st_size")
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| READ.into())
}

// Stop at the first chunk when it already contains a usable embedded thumbnail.
async fn read_apple(
    afc: &mut AfcClient,
    path: String,
    limit: u64,
    mut receive: impl FnMut(&[u8]) -> Result<bool>,
) -> Result<()> {
    let mut left = apple_size(afc, &path).await?;
    if left > limit {
        return Err("phoneNoPreview".into());
    }
    let mut file = afc
        .open(path, AfcFopenMode::RdOnly)
        .await
        .map_err(|_| READ)?;
    let result: Result<()> = async {
        let mut chunk = 128 * 1024;
        while left > 0 {
            let bytes = file
                .read_n(left.min(chunk) as usize)
                .await
                .map_err(|_| READ)?;
            if bytes.is_empty() || bytes.len() as u64 > left {
                return Err(READ.into());
            }
            if !receive(&bytes)? {
                break;
            }
            left -= bytes.len() as u64;
            chunk = 512 * 1024;
        }
        Ok(())
    }
    .await;
    let closed = file.close().await;
    result?;
    closed.map_err(|_| READ.into())
}

async fn save(phone: &Phone, parts: &[&str], folder: &Path) -> Result<std::path::PathBuf> {
    let name = parts.last().ok_or(READ)?;
    let dest = folder.join(name);
    if dest.symlink_metadata().is_ok() {
        return Err("errExists".into());
    }
    let mut tmp = tempfile::NamedTempFile::new_in(folder)?;
    phone.read(parts, &mut tmp, u64::MAX).await?;
    tmp.persist_noclobber(&dest).map_err(|e| e.error)?;
    Ok(dest)
}

const THUMB_SIDE: u32 = 224;
const PREVIEW_SIDE: u32 = 1600;

fn video_format(ext: &str) -> bool {
    cfg!(target_os = "macos") && matches!(ext, "mov" | "mp4" | "m4v")
}

fn preview_extension(parts: &[&str]) -> Result<String> {
    let name = parts.last().ok_or(READ)?;
    let ext = name.rsplit_once('.').ok_or(READ)?.1.to_ascii_lowercase();
    if photo_icon(&ext, name) != "image" && !video_format(&ext) {
        return Err("phoneNoPreview".into());
    }
    Ok(ext)
}

#[cfg(target_os = "macos")]
fn camera_format(ext: &str) -> bool {
    matches!(ext, "heic" | "heif" | "jpg" | "jpeg")
}

fn embedded_thumbnail(_ext: &str, _prefix: &[u8]) -> Option<Value> {
    #[cfg(target_os = "macos")]
    if camera_format(_ext) {
        return image_io::thumbnail(_prefix.to_vec(), THUMB_SIDE, true).ok();
    }
    None
}

fn decode_photo(bytes: Vec<u8>, _ext: &str, small: bool) -> Result<Value> {
    let side = if small { THUMB_SIDE } else { PREVIEW_SIDE };
    #[cfg(target_os = "macos")]
    if camera_format(_ext) {
        return image_io::thumbnail(bytes, side, false);
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    actions::thumbnail(reader, side).map_err(|_| "phoneNoPreview".into())
}

// Reuse only the read-only media connection for a burst of visible previews.
// Drop it on idle, error, timeout, device change or any other operation.
pub struct MediaSession {
    id: String,
    afc: AfcClient,
}

async fn process(req: &Request, session: &mut Option<MediaSession>) -> Result<Value> {
    let path = if req.op == "phoneCopy" {
        req.paths.first().and_then(|p| p.to_str()).ok_or(READ)?
    } else {
        &req.path
    };
    let previous = session.take();
    let (id, parts) = parse(path)?;
    let small = req.op == "phoneThumb";
    if (small || (req.op == "phonePreview" && req.flag))
        && let ["media", rest @ ..] = parts.as_slice()
    {
        let ext = preview_extension(rest)?;
        let (name, parent) = rest.split_last().ok_or(READ)?;
        let mut media = match previous.filter(|s| s.id == id) {
            Some(s) => s,
            None => {
                let Phone::Apple(provider) = Phone::connect(id).await? else {
                    return Err(READ.into());
                };
                MediaSession {
                    id: id.into(),
                    afc: AfcClient::connect(&provider).await.map_err(|_| APPLE)?,
                }
            }
        };
        let folder = checked_folder(&mut media.afc, String::new(), parent).await?;
        #[cfg(target_os = "macos")]
        if video_format(&ext) {
            let side = if small { THUMB_SIDE } else { PREVIEW_SIDE };
            let value = video::apple(
                &mut media.afc,
                format!("{folder}/{name}"),
                ext == "mov",
                side,
            )
            .await?;
            *session = Some(media);
            return Ok(value);
        }
        let mut bytes = Vec::new();
        let mut embedded: Option<Value> = None;
        read_apple(
            &mut media.afc,
            format!("{folder}/{name}"),
            PHOTO_LIMIT,
            |chunk| {
                if small && bytes.is_empty() {
                    embedded = embedded_thumbnail(&ext, chunk);
                    if embedded.is_some() {
                        return Ok(false);
                    }
                }
                bytes.extend_from_slice(chunk);
                Ok(true)
            },
        )
        .await?;
        *session = Some(media);
        return match embedded {
            Some(value) => Ok(value),
            None => decode_photo(bytes, &ext, small),
        };
    }
    drop(previous);
    let phone = Phone::connect(id).await?;
    let result = run(&phone, req, id, &parts).await;
    if let Phone::Android(device) = phone {
        let _ = device.close().await;
    }
    result
}

async fn run(phone: &Phone, req: &Request, id: &str, parts: &[&str]) -> Result<Value> {
    match req.op.as_str() {
        "phoneList" => Ok(Value::Array(phone.list(parts).await?)),
        "phoneCopy" => {
            let folder = crate::catalog::resolve(&req.path)?;
            let mut saved = vec![];
            for path in &req.paths {
                let (other, parts) = parse(path.to_str().ok_or(READ)?)?;
                if id != other {
                    return Err(READ.into());
                }
                saved.push(save(phone, &parts, &folder).await?);
            }
            Ok(json!(saved))
        }
        #[cfg(target_os = "macos")]
        "phoneOpen" => {
            // Never hand phone movies to Quick Look, even when the codec or
            // transport cannot supply the first frame.
            let name = parts.last().ok_or(READ)?;
            let ext = name
                .rsplit_once('.')
                .map(|(_, ext)| ext.to_ascii_lowercase())
                .unwrap_or_default();
            if file_icon(&ext, name) == "film" {
                return Err("phoneNoFrame".into());
            }
            if preview_extension(parts).is_ok() {
                return Err("phoneNoPreview".into());
            }
            // Keep the private copy only for the lifetime of the Quick Look panel.
            let tmp = tempfile::tempdir()?;
            let path = save(phone, parts, tmp.path()).await?;
            let mut child = std::process::Command::new("/usr/bin/qlmanage")
                .arg("-p")
                .arg(path)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()?;
            std::thread::spawn(move || {
                let _ = child.wait();
                drop(tmp);
            });
            Ok(Value::Null)
        }
        "phonePreview" if !req.flag => {
            let mut bytes = Vec::new();
            phone.read(parts, &mut bytes, 1024 * 1024).await?;
            Ok(actions::text_preview(&bytes))
        }
        "phonePreview" | "phoneThumb" => {
            let ext = preview_extension(parts)?;
            #[cfg(target_os = "macos")]
            if video_format(&ext) {
                let side = if req.op == "phoneThumb" {
                    THUMB_SIDE
                } else {
                    PREVIEW_SIDE
                };
                let (name, parent) = parts.split_last().ok_or(READ)?;
                return match phone {
                    Phone::Apple(provider) => {
                        let (mut afc, folder) = apple_folder(provider, parent).await?;
                        video::apple(&mut afc, format!("{folder}/{name}"), ext == "mov", side).await
                    }
                    Phone::Android(device) => {
                        if !device.capabilities().supports_partial_download {
                            return Err("phoneNoFrame".into());
                        }
                        let (storage, parent) = mtp_folder(device, parent).await?;
                        let object = storage
                            .list_objects(parent)
                            .await
                            .map_err(|_| ANDROID)?
                            .into_iter()
                            .find(|o| o.filename == *name && o.is_file())
                            .ok_or(READ)?;
                        video::android(&storage, object.handle, object.size, ext == "mov", side)
                            .await
                    }
                };
            }
            let mut bytes = Vec::new();
            phone.read(parts, &mut bytes, PHOTO_LIMIT).await?;
            decode_photo(bytes, &ext, req.op == "phoneThumb")
        }
        _ => Err("errCommand".into()),
    }
}

pub fn handle(
    runtime: &tokio::runtime::Runtime,
    req: &Request,
    session: &mut Option<MediaSession>,
) -> Result<Value> {
    runtime.block_on(async {
        let seconds = match req.op.as_str() {
            "phoneOpen" | "phoneCopy" => 3600,
            "phoneList" => 120,
            _ => 30,
        };
        tokio::time::timeout(Duration::from_secs(seconds), process(req, session))
            .await
            .map_err(|_| READ)?
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_remote_paths() {
        for p in [
            "/tmp/file",
            "@phone:",
            "@phone:1/../file",
            "@phone:1//x",
            "@phone:1/a\\b",
        ] {
            assert!(parse(p).is_err());
        }
        assert_eq!(
            parse("@phone:1/media/DCIM").unwrap(),
            ("1", vec!["media", "DCIM"])
        );
    }

    #[test]
    #[ignore = "requires an unlocked iPhone trusted by the host"]
    fn connected_iphone() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let info = nusb::list_devices()
                    .await
                    .unwrap()
                    .find(|d| d.product_string() == Some("iPhone"))
                    .expect("iPhone");
                let id = devices::usb_id(&info);
                let d = devices::list().unwrap();
                assert!(d.as_array().unwrap().iter().any(|d| d["id"] == id));
                let phone = Phone::connect(&id).await.expect("USB");
                assert_eq!(phone.list(&[]).await.expect("AFC").len(), 2);
                let media = phone.list(&["media"]).await.expect("media");
                eprintln!(
                    "Media available: {}, DCIM: {}",
                    !media.is_empty(),
                    media.iter().any(|e| e["name"] == "DCIM")
                );
                let apps = phone.list(&["apps"]).await.expect("shared apps");
                if let Some(app) = apps.first() {
                    phone
                        .list(&["apps", app["key"].as_str().unwrap()])
                        .await
                        .expect("documents");
                }
            });
    }

    #[test]
    #[cfg(target_os = "macos")]
    #[ignore = "requires a trusted iPhone with a local HEIC or JPEG in DCIM"]
    fn connected_iphone_photo() {
        check_camera_preview(&["heic", "jpg", "jpeg"], false);
    }

    #[test]
    #[cfg(target_os = "macos")]
    #[ignore = "requires a trusted iPhone with a local MOV or MP4 in DCIM"]
    fn connected_iphone_video() {
        check_camera_preview(&["mov", "mp4", "m4v"], true);
    }

    #[cfg(target_os = "macos")]
    fn check_camera_preview(extensions: &[&str], video: bool) {
        use base64::prelude::*;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let info = nusb::list_devices()
                .await
                .unwrap()
                .find(|d| d.product_string() == Some("iPhone"))
                .expect("iPhone");
            let id = devices::usb_id(&info);
            let phone = Phone::connect(&id).await.expect("USB");
            let (mut afc, _) = apple_folder(
                match &phone {
                    Phone::Apple(p) => p,
                    _ => unreachable!(),
                },
                &["media"],
            )
            .await
            .unwrap();
            for folder in afc.list_dir("/DCIM").await.unwrap() {
                if !valid(&folder) {
                    continue;
                }
                let Ok(files) = afc.list_dir(format!("/DCIM/{folder}")).await else {
                    continue;
                };
                for ext in extensions {
                    let Some(file) = files
                        .iter()
                        .find(|f| valid(f) && f.to_lowercase().ends_with(&format!(".{ext}")))
                    else {
                        continue;
                    };
                    let mut file_for_test = file;
                    if video {
                        let mut best = file;
                        let mut best_size = 0;
                        for candidate in files
                            .iter()
                            .filter(|f| valid(f) && f.to_lowercase().ends_with(&format!(".{ext}")))
                            .take(30)
                        {
                            let path = format!("/DCIM/{folder}/{candidate}");
                            if let Ok(size) = apple_size(&mut afc, &path).await
                                && size > best_size
                            {
                                best = candidate;
                                best_size = size;
                                if size > 32 * 1024 * 1024 {
                                    break;
                                }
                            }
                        }
                        file_for_test = best;
                    }
                    let mut session = None;
                    for (op, side) in [
                        ("phoneThumb", 224),
                        ("phoneThumb", 224),
                        ("phonePreview", 1600),
                    ] {
                        let start = std::time::Instant::now();
                        let value = process(
                            &Request {
                                op: op.into(),
                                path: format!("@phone:{id}/media/DCIM/{folder}/{file_for_test}"),
                                flag: true,
                                ..Default::default()
                            },
                            &mut session,
                        )
                        .await
                        .unwrap();
                        let bytes = BASE64_STANDARD
                            .decode(
                                value
                                    .as_str()
                                    .unwrap()
                                    .strip_prefix("data:image/jpeg;base64,")
                                    .unwrap(),
                            )
                            .unwrap();
                        let img = image::load_from_memory(&bytes).unwrap();
                        assert!(img.width().max(img.height()) <= side);
                        eprintln!(
                            "{op} {ext} {}x{} {:?}",
                            img.width(),
                            img.height(),
                            start.elapsed()
                        );
                    }
                    return;
                }
            }
            panic!("No matching camera file found");
        });
    }

    #[test]
    fn photo_sizes_and_format_filter() {
        use base64::prelude::*;
        assert_eq!(
            preview_extension(&["clip.MOV"]).is_ok(),
            cfg!(target_os = "macos")
        );
        assert!(preview_extension(&["doc.svg"]).is_err());
        assert!(decode_photo(vec![0; 20], "jpg", true).is_err());
        #[cfg(target_os = "macos")]
        assert_eq!(entry("CAM.HEIC", Some(5000), None)["icon"], "image");
        for (format, ext) in [
            (image::ImageFormat::Png, "png"),
            (image::ImageFormat::Jpeg, "jpg"),
        ] {
            let mut input = std::io::Cursor::new(Vec::new());
            image::RgbImage::new(480, 240)
                .write_to(&mut input, format)
                .unwrap();
            for (small, width) in [(true, THUMB_SIDE), (false, 480)] {
                let result = decode_photo(input.get_ref().clone(), ext, small).unwrap();
                let encoded = result.as_str().unwrap().split_once(',').unwrap().1;
                let bytes = BASE64_STANDARD.decode(encoded).unwrap();
                let image = image::load_from_memory(&bytes).unwrap();
                assert_eq!((image.width(), image.height()), (width, width / 2));
            }
        }
    }

    #[test]
    fn android_folders_and_download() {
        use mtp_rs::virtual_device::{VirtualDeviceConfig, VirtualStorageConfig};
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let tmp = tempfile::tempdir().unwrap();
                std::fs::create_dir(tmp.path().join("Download")).unwrap();
                let content = vec![45u8; 1000000];
                std::fs::write(tmp.path().join("Download/файл.txt"), &content).unwrap();
                let phone = Phone::Android(
                    MtpDevice::builder()
                        .open_virtual(VirtualDeviceConfig {
                            storages: vec![VirtualStorageConfig {
                                description: "Internal".into(),
                                capacity: 100000000,
                                backing_dir: tmp.path().to_owned(),
                                read_only: true,
                            }],
                            ..Default::default()
                        })
                        .await
                        .unwrap(),
                );
                let stores = phone.list(&[]).await.unwrap();
                let id = stores[0]["key"].as_str().unwrap();
                assert_eq!(phone.list(&[id]).await.unwrap()[0]["name"], "Download");
                let files = phone.list(&[id, "Download"]).await.unwrap();
                assert_eq!(files[0]["name"], "файл.txt");
                assert_eq!(files[0]["icon"], "text");
                let mut out = vec![];
                let file = &[id, "Download", "файл.txt"];
                assert!(phone.read(file, &mut out, 99).await.is_err());
                phone.read(file, &mut out, u64::MAX).await.unwrap();
                assert_eq!(out, content);
                let text = run(
                    &phone,
                    &Request {
                        op: "phonePreview".into(),
                        ..Default::default()
                    },
                    id,
                    file,
                )
                .await
                .unwrap();
                assert_eq!(text.as_str().unwrap().len(), 8192);
                image::RgbImage::new(32, 24)
                    .save(tmp.path().join("photo.png"))
                    .unwrap();
                let thumb = run(
                    &phone,
                    &Request {
                        op: "phoneThumb".into(),
                        ..Default::default()
                    },
                    id,
                    &[id, "photo.png"],
                )
                .await
                .unwrap();
                assert!(
                    thumb
                        .as_str()
                        .unwrap()
                        .starts_with("data:image/png;base64,")
                );
                let dest = tempfile::tempdir().unwrap();
                let saved = save(&phone, file, dest.path()).await.unwrap();
                assert_eq!(std::fs::read(&saved).unwrap(), content);
                std::fs::write(&saved, b"existing").unwrap();
                assert!(save(&phone, file, dest.path()).await.is_err());
                assert_eq!(std::fs::read(&saved).unwrap(), b"existing");
                assert!(
                    save(&phone, &[id, "Download", "missing"], dest.path())
                        .await
                        .is_err()
                );
                assert_eq!(std::fs::read_dir(dest.path()).unwrap().count(), 1);
            });
    }
}
