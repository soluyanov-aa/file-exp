//! USB inventory. Only read public descriptors, without opening a device session.
use crate::catalog::Result;
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize)]
struct Device {
    id: String,
    name: String,
    vendor: String,
    product: String,
    mobile: bool,
    files: bool,
}

impl Device {
    fn new(id: String, name: String, vendor: String, vid: u16, pid: u16) -> Self {
        let name = name.trim().to_owned();
        let lower = name.to_lowercase();
        // USB has no phone class. Keep unfamiliar models visible as generic devices.
        let mobile = [
            "iphone",
            "ipad",
            "ipod",
            "android",
            "smartphone",
            "mobile phone",
            "galaxy",
            "pixel ",
            "redmi",
            "oneplus",
            "xiaomi",
            "mtp",
        ]
        .iter()
        .any(|token| lower.contains(token));
        Self {
            id,
            name,
            vendor: vendor.trim().to_owned(),
            product: format!("{vid:04X}:{pid:04X}"),
            mobile,
            files: mobile,
        }
    }
}

pub fn usb_id(info: &nusb::DeviceInfo) -> String {
    #[cfg(target_os = "macos")]
    return info.registry_entry_id().to_string();
    #[cfg(target_os = "linux")]
    return info
        .sysfs_path()
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
}

pub fn mtp(info: &nusb::DeviceInfo) -> bool {
    info.interfaces().any(|i| {
        (matches!(i.class(), 6 | 255) && i.subclass() == 1 && i.protocol() == 1)
            || i.interface_string()
                .is_some_and(|s| s.to_uppercase().contains("MTP"))
    })
}

pub fn list() -> Result<Value> {
    use nusb::MaybeFuture;
    #[cfg(target_os = "macos")]
    let mut devices = mac::scan()?;
    #[cfg(target_os = "linux")]
    let mut devices = scan_sysfs("/sys/bus/usb/devices".as_ref()).map_err(|_| "errDevices")?;
    // Some Android models expose only a model code as the USB product name.
    if let Ok(usb) = nusb::list_devices().wait() {
        for info in usb.filter(mtp) {
            if let Some(device) = devices.iter_mut().find(|d| d.id == usb_id(&info)) {
                device.files = true;
            }
        }
    }
    devices.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(serde_json::to_value(devices)?)
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use core_foundation::{
        base::{CFAllocatorRef, CFType, CFTypeRef, TCFType},
        boolean::CFBoolean,
        dictionary::{CFDictionaryRef, CFMutableDictionaryRef},
        number::CFNumber,
        string::{CFString, CFStringRef},
    };
    use std::{ffi::c_char, ptr};

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOServiceMatching(name: *const c_char) -> CFMutableDictionaryRef;
        fn IOServiceGetMatchingServices(
            port: u32,
            matching: CFDictionaryRef,
            iter: *mut u32,
        ) -> i32;
        fn IOIteratorNext(iter: u32) -> u32;
        fn IOObjectRelease(object: u32) -> i32;
        fn IORegistryEntryGetRegistryEntryID(entry: u32, id: *mut u64) -> i32;
        fn IORegistryEntryCreateCFProperty(
            entry: u32,
            key: CFStringRef,
            allocator: CFAllocatorRef,
            options: u32,
        ) -> CFTypeRef;
    }

    struct Handle(u32);

    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe { IOObjectRelease(self.0) };
        }
    }

    impl Handle {
        fn property(&self, key: &str) -> Option<CFType> {
            let key = CFString::new(key);
            let value = unsafe {
                IORegistryEntryCreateCFProperty(self.0, key.as_concrete_TypeRef(), ptr::null(), 0)
            };
            // The Create call transfers ownership of a non-null result.
            (!value.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(value) })
        }

        fn text(&self, key: &str) -> String {
            self.property(key)
                .and_then(|v| v.downcast_into::<CFString>())
                .map(|s| s.to_string())
                .unwrap_or_default()
        }

        fn number(&self, key: &str) -> Option<u16> {
            let n = self.property(key)?.downcast_into::<CFNumber>()?;
            Some(n.to_i32()? as u16)
        }

        fn device(&self) -> Option<Device> {
            if self.number("bDeviceClass")? == 9
                || self
                    .property("Built-In")
                    .and_then(|v| v.downcast_into::<CFBoolean>())
                    .is_some_and(bool::from)
                || self.text("non-removable") == "yes"
            {
                return None;
            }
            // Registry IDs distinguish identical devices without reading serial numbers.
            let mut id = 0;
            if unsafe { IORegistryEntryGetRegistryEntryID(self.0, &mut id) } != 0 {
                return None;
            }
            Some(Device::new(
                id.to_string(),
                self.text("USB Product Name"),
                self.text("USB Vendor Name"),
                self.number("idVendor")?,
                self.number("idProduct")?,
            ))
        }
    }

    pub(super) fn scan() -> Result<Vec<Device>> {
        let mut iter = 0;
        // GetMatchingServices consumes the dictionary even on failure.
        let matching = unsafe { IOServiceMatching(c"IOUSBDevice".as_ptr()) };
        if matching.is_null()
            || unsafe { IOServiceGetMatchingServices(0, matching, &mut iter) } != 0
        {
            return Err("errDevices".into());
        }
        let mut devices = vec![];
        if iter != 0 {
            let iter = Handle(iter);
            loop {
                let entry = unsafe { IOIteratorNext(iter.0) };
                if entry == 0 {
                    break;
                }
                if let Some(device) = Handle(entry).device() {
                    devices.push(device);
                }
            }
        }
        Ok(devices)
    }
}

#[cfg(any(target_os = "linux", test))]
fn scan_sysfs(root: &std::path::Path) -> std::io::Result<Vec<Device>> {
    use std::fs;
    Ok(fs::read_dir(root)?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let read = |key: &str| fs::read_to_string(path.join(key)).unwrap_or_default();
            let hex = |key: &str| u16::from_str_radix(read(key).trim(), 16).ok();
            // Skip interface nodes, USB hubs and built-in peripherals.
            if hex("bDeviceClass")? == 9 || read("removable").trim() == "fixed" {
                return None;
            }
            Some(Device::new(
                entry.file_name().into_string().ok()?,
                read("product"),
                read("manufacturer"),
                hex("idVendor")?,
                hex("idProduct")?,
            ))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn distinguishes_phones_and_preserves_unknown_models() {
        for name in ["iPhone", "iPad", "Galaxy S24", "Android", "Pixel 8"] {
            assert!(Device::new("1".into(), name.into(), "Vendor".into(), 1, 2).mobile);
        }
        let d = Device::new("2".into(), " Camera\n".into(), "".into(), 0xab, 0x9fff);
        assert!(!d.mobile);
        assert_eq!(d.name, "Camera");
        assert_eq!(d.product, "00AB:9FFF");
    }

    #[test]
    fn sysfs_handles_duplicate_models_and_removal() {
        let root = std::env::temp_dir().join(format!("file-exp-usb-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        for (port, class, removable) in [
            ("1-1", "00", "removable"),
            ("1-2", "00", "unknown"),
            ("1-3", "ef", "fixed"),
            ("usb1", "09", "unknown"),
            ("1-1:1.0", "", ""),
        ] {
            let path = root.join(port);
            fs::create_dir(&path).unwrap();
            for (key, value) in [
                ("bDeviceClass", class),
                ("removable", removable),
                ("product", "iPhone\n"),
                ("idVendor", "05ac"),
                ("idProduct", "12a8"),
                ("serial", "private"),
            ] {
                fs::write(path.join(key), value).unwrap();
            }
        }
        let devices = scan_sysfs(&root).unwrap();
        assert_eq!(devices.len(), 2);
        assert_ne!(devices[0].id, devices[1].id);
        assert!(!serde_json::to_string(&devices).unwrap().contains("private"));
        fs::remove_dir_all(root.join("1-1")).unwrap();
        assert_eq!(scan_sysfs(&root).unwrap()[0].id, "1-2");
        fs::remove_dir_all(root).unwrap();
    }
}
