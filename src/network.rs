//! macOS network shares. Only explicit user actions initiate discovery or a mount.
use crate::catalog::Result;
use objc2::rc::{Retained, autoreleasepool};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSArray, NSString, NSURL};
use serde_json::{Value, json};
use std::ffi::{CStr, c_void};
use std::path::Path;
use std::ptr;
use url::Url;

#[link(name = "NetFS", kind = "framework")]
unsafe extern "C" {
    fn NetFSMountURLSync(
        url: *const NSURL,
        mount_path: *const NSURL,
        user: *const NSString,
        password: *const NSString,
        open_options: *mut c_void,
        mount_options: *mut c_void,
        mountpoints: *mut *mut NSArray<NSString>,
    ) -> i32;
}

pub fn server_url(input: &str) -> Result<Url> {
    let input = input.trim();
    let address = if let Some(unc) = input.strip_prefix(r"\\") {
        format!("smb://{}", unc.replace('\\', "/"))
    } else if !input.contains("://") {
        format!("smb://{input}")
    } else {
        input.to_owned()
    };
    let (scheme, rest) = address.split_once("://").ok_or("errServer")?;
    let host = rest.split('/').next().unwrap_or_default();
    if !matches!(
        scheme.to_ascii_lowercase().as_str(),
        "smb" | "afp" | "nfs" | "https" | "http"
    ) || address.chars().any(char::is_control)
        || address.contains(['\\', '?', '#'])
        || host.is_empty()
        || host.contains(['@', '%'])
        || host.ends_with(':')
        || host.chars().any(char::is_whitespace)
    {
        return Err("errServer".into());
    }
    let url = Url::parse(&address).map_err(|_| "errServer")?;
    if url
        .host_str()
        .is_none_or(|h| h.is_empty() || h == "." || h == "..")
        || url.port() == Some(0)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("errServer".into());
    }
    Ok(url)
}

pub fn connect(address: &str) -> Result<Value> {
    let address = server_url(address)?;
    autoreleasepool(|_| {
        let url = NSURL::URLWithString(&NSString::from_str(address.as_str())).ok_or("errServer")?;
        let mut points = ptr::null_mut();
        // NSURL and NSArray<NSString> bridge to CFURL and CFArray<CFString>.
        // NetAuth handles both share selection and credentials in its own UI.
        let status = unsafe {
            NetFSMountURLSync(
                &*url,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                &mut points,
            )
        };
        // NetFS returns an owned array of POSIX mount paths.
        let paths = unsafe { Retained::from_raw(points) };
        match status {
            -128 | libc::ECANCELED => return Ok(Value::Null),
            libc::EACCES | libc::EPERM => return Err("errDenied".into()),
            -5998 | -6003 | libc::ENOENT => return Err("errNoShares".into()),
            0 | libc::EEXIST => (),
            _ => return Err("errConnect".into()),
        }
        let paths = paths
            .iter()
            .flat_map(|array| array.iter())
            .map(|s| s.to_string())
            .filter(|p| Path::new(p).is_absolute())
            .collect::<Vec<_>>();
        Ok(json!(paths))
    })
}

// Use the cached mount table instead of querying every remote filesystem on
// every folder change. getfsstat writes into our own buffer on each worker.
pub fn volumes() -> Vec<Value> {
    let flags = libc::MNT_NOWAIT;
    // SAFETY: null/zero queries the required number of entries.
    let count = unsafe { libc::getfsstat(ptr::null_mut(), 0, flags) };
    if count <= 0 {
        return vec![];
    }
    let mut entries = Vec::<libc::statfs>::with_capacity(count as usize + 8);
    let Ok(bytes) = i32::try_from(entries.capacity() * size_of::<libc::statfs>()) else {
        return vec![];
    };
    // SAFETY: The kernel initializes at most 'bytes' of complete statfs entries.
    unsafe {
        let written = libc::getfsstat(entries.as_mut_ptr(), bytes, flags);
        if written <= 0 {
            return vec![];
        }
        entries.set_len((written as usize).min(entries.capacity()));
    }
    entries
        .iter()
        .filter_map(|m| {
            // SAFETY: f_mntonname and f_fstypename are NUL-terminated kernel fields.
            let path = unsafe { CStr::from_ptr(m.f_mntonname.as_ptr()) }
                .to_str()
                .ok()?;
            let fs = unsafe { CStr::from_ptr(m.f_fstypename.as_ptr()) }
                .to_str()
                .ok()?;
            let name = Path::new(path).file_name()?.to_str()?;
            let network = matches!(fs, "smbfs" | "afpfs" | "nfs" | "webdav");
            if m.f_flags & libc::MNT_DONTBROWSE as u32 != 0
                || (!network && Path::new(path).parent() != Some(Path::new("/Volumes")))
            {
                return None;
            }
            Some(json!({"path":path, "name":name, "dir":true, "icon":"drive",
            "network":network, "filesystem":fs,
            "free":m.f_bavail.checked_mul(m.f_bsize.into()),
            "total":m.f_blocks.checked_mul(m.f_bsize.into())}))
        })
        .collect()
}

pub fn disconnect(path: &str) -> Result<Value> {
    if !volumes()
        .iter()
        .any(|v| v["network"] == true && v["path"] == path)
    {
        return Err("errNetworkDrive".into());
    }
    autoreleasepool(|_| {
        let url = NSURL::from_directory_path(path).ok_or("errNetworkDrive")?;
        NSWorkspace::sharedWorkspace()
            .unmountAndEjectDeviceAtURL_error(&url)
            .map_err(|_| "errDisconnect")?;
        Ok(Value::Null)
    })
}

pub use bonjour::discover;
#[allow(deprecated)] // Foundation supports the same deployment targets as the app.
mod bonjour {
    use super::*;
    use objc2::{
        AnyThread, DefinedClass, Message, define_class, msg_send, runtime::ProtocolObject,
    };
    use objc2_foundation::{
        NSDate, NSDictionary, NSNetService, NSNetServiceBrowser, NSNetServiceBrowserDelegate,
        NSNetServiceDelegate, NSNumber, NSObject, NSObjectProtocol, NSRunLoop, ns_string,
    };
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    struct State {
        services: RefCell<Vec<Retained<NSNetService>>>,
        failed: Cell<bool>,
    }

    define_class!(
        // SAFETY: Browser and services deliver callbacks on this worker's run loop.
        #[unsafe(super = NSObject)]
        #[ivars = State]
        struct ShareBrowser;

        unsafe impl NSObjectProtocol for ShareBrowser {}
        unsafe impl NSNetServiceDelegate for ShareBrowser {}
        unsafe impl NSNetServiceBrowserDelegate for ShareBrowser {
            #[unsafe(method(netServiceBrowser:didFindService:moreComing:))]
            fn found(&self, _: &NSNetServiceBrowser, service: &NSNetService, _: bool) {
                if self.ivars().services.borrow().len() >= 128 {
                    return;
                }
                self.ivars().services.borrow_mut().push(service.retain());
                // SAFETY: we clear the delegate before dropping this browser.
                unsafe {
                    service.setDelegate(Some(ProtocolObject::from_ref(self)));
                }
                service.resolveWithTimeout(2.);
            }

            #[unsafe(method(netServiceBrowser:didRemoveService:moreComing:))]
            fn removed(&self, _: &NSNetServiceBrowser, service: &NSNetService, _: bool) {
                self.ivars().services.borrow_mut().retain(|s| {
                    if **s != *service {
                        return true;
                    }
                    s.stop();
                    unsafe {
                        s.setDelegate(None);
                    }
                    false
                });
            }

            #[unsafe(method(netServiceBrowser:didNotSearch:))]
            fn failed(&self, _: &NSNetServiceBrowser, _: &NSDictionary<NSString, NSNumber>) {
                self.ivars().failed.set(true);
            }
        }
    );

    pub fn discover() -> Result<Value> {
        autoreleasepool(|_| {
            let this = ShareBrowser::alloc().set_ivars(State::default());
            // SAFETY: NSObject init returns the initialized subclass instance.
            let delegate: Retained<ShareBrowser> = unsafe { msg_send![super(this), init] };
            let browser = NSNetServiceBrowser::new();
            // SAFETY: the unretained delegate outlives the search and all resolutions.
            unsafe {
                browser.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            }
            browser
                .searchForServicesOfType_inDomain(ns_string!("_smb._tcp."), ns_string!("local."));
            NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(2.5));
            browser.stop();
            unsafe {
                browser.setDelegate(None);
            }
            let mut servers = std::collections::BTreeMap::new();
            for service in delegate.ivars().services.take() {
                let host = service.hostName();
                let port = service.port();
                service.stop();
                unsafe {
                    service.setDelegate(None);
                }
                let Some(host) = host else { continue };
                let host = host.to_string();
                let host = host.trim_end_matches('.');
                if !(1..=65535).contains(&port) || host.contains('/') {
                    continue;
                }
                let address = if port == 445 {
                    format!("smb://{host}")
                } else {
                    format!("smb://{host}:{port}")
                };
                if server_url(&address).is_ok() {
                    servers.insert(address, service.name().to_string());
                }
            }
            if delegate.ivars().failed.get() {
                return Err("errDiscovery".into());
            }
            Ok(Value::Array(
                servers
                    .into_iter()
                    .map(|(address, name)| json!({"address":address,"name":name}))
                    .collect(),
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        actions::{self, Request},
        catalog::{self, Settings},
    };

    #[test]
    fn parses_server_addresses_and_unc_paths() {
        for (input, expected) in [
            ("NAS/Shared Files", "smb://NAS/Shared%20Files"),
            (r"\\nas\Photos", "smb://nas/Photos"),
            ("smb://[::1]:1445/share", "smb://[::1]:1445/share"),
            ("smb://server/Кот", "smb://server/%D0%9A%D0%BE%D1%82"),
            ("nfs://server/export", "nfs://server/export"),
            ("afp://mac.local", "afp://mac.local"),
            (
                "https://files.example.org/dav",
                "https://files.example.org/dav",
            ),
        ] {
            assert_eq!(server_url(input).unwrap().as_str(), expected);
        }
    }

    #[test]
    fn rejects_credentials_and_non_server_urls_before_mounting() {
        for input in [
            "",
            "/tmp",
            "smb://",
            "smb:///path",
            "file:///etc",
            "ssh://host",
            "smb://name:secret@nas/share",
            "guest@server",
            "smb://user%40host",
            "https://server/dav?token=secret",
            "smb://bad server",
            "smb://srv:0",
            "smb://host\nname",
            "smb://server/share#fragment",
        ] {
            assert!(server_url(input).is_err(), "{input}");
        }
        for path in ["/", "/Volumes", "/tmp", "@network"] {
            assert!(disconnect(path).is_err());
        }
    }

    #[test]
    fn saved_servers_are_optional_and_deduplicated() {
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        let server = |url: &str, flag| Request {
            op: "server".into(),
            path: url.into(),
            flag,
            ..Default::default()
        };
        assert!(settings.servers.is_empty());
        for addr in [r"\\nas\Photos", "smb://nas/Photos"] {
            actions::apply(&mut settings, server(addr, true)).unwrap();
        }
        assert!(actions::apply(&mut settings, server("user:pw@nas", true)).is_err());
        assert_eq!(settings.servers, ["smb://nas/Photos"]);
        let page = catalog::list(&settings, "@network", "").unwrap();
        assert_eq!(page["path"], "@network");
        assert_eq!(page["settings"]["servers"][0], "smb://nas/Photos");
        actions::apply(&mut settings, server("nas/Photos", false)).unwrap();
        assert!(settings.servers.is_empty());
    }
}
