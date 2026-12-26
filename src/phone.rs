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

const APPLE: &str = "errIphone";
const ANDROID: &str = "errMtp";
const READ: &str = "errPhoneRead";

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
        file_icon(&ext, name)
    };
    json!({"key":name, "name":name, "dir":size.is_none(), "icon":icon, "ext":ext,
           "size":size, "modified":modified, "phone":true})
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
                let stat = afc.get_file_info_raw(&path).await.map_err(|_| READ)?;
                if stat.get("st_ifmt").map(String::as_str) != Some("S_IFREG") {
                    return Err(READ.into());
                }
                let mut left = stat
                    .get("st_size")
                    .and_then(|n| n.parse::<u64>().ok())
                    .ok_or(READ)?;
                if left > limit {
                    return Err("phoneNoPreview".into());
                }
                let mut file = afc
                    .open(path, AfcFopenMode::RdOnly)
                    .await
                    .map_err(|_| READ)?;
                while left > 0 {
                    let bytes = file
                        .read_n(left.min(512 * 1024) as usize)
                        .await
                        .map_err(|_| READ)?;
                    if bytes.is_empty() || bytes.len() as u64 > left {
                        return Err(READ.into());
                    }
                    out.write_all(&bytes)?;
                    left -= bytes.len() as u64;
                }
                file.close().await.map_err(|_| READ)?;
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
    let (mut afc, mut path, rest) = match parts {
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
    for part in rest {
        path.push('/');
        path.push_str(part);
        let stat = afc.get_file_info_raw(&path).await.map_err(|_| READ)?;
        if stat.get("st_ifmt").map(String::as_str) != Some("S_IFDIR") {
            return Err(READ.into());
        }
    }
    Ok((afc, path))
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

async fn process(req: &Request) -> Result<Value> {
    let path = if req.op == "phoneCopy" {
        req.paths.first().and_then(|p| p.to_str()).ok_or(READ)?
    } else {
        &req.path
    };
    let (id, parts) = parse(path)?;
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
        "phonePreview" => {
            let mut tmp = tempfile::NamedTempFile::new()?;
            phone
                .read(
                    parts,
                    &mut tmp,
                    if req.flag {
                        32 * 1024 * 1024
                    } else {
                        1024 * 1024
                    },
                )
                .await?;
            actions::preview(&Request {
                op: if req.flag { "thumb" } else { "text" }.into(),
                path: tmp.path().to_str().ok_or(READ)?.into(),
                flag: true,
                ..Request::default()
            })
        }
        _ => Err("errCommand".into()),
    }
}

pub fn handle(runtime: &tokio::runtime::Runtime, req: &Request) -> Result<Value> {
    runtime.block_on(async {
        let seconds = match req.op.as_str() {
            "phoneOpen" | "phoneCopy" => 3600,
            "phoneList" => 120,
            _ => 30,
        };
        tokio::time::timeout(Duration::from_secs(seconds), process(req))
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
