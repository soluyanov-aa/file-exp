//! AVFoundation runs on a blocking worker. All device I/O stays on the USB
//! runtime with one outstanding request and a fixed per-frame transfer budget.
use super::{READ, image_io};
use crate::catalog::Result;
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use idevice::afc::{AfcClient, opcode::AfcFopenMode};
use mtp_rs::mtp::{ByteRange, ObjectHandle, Storage};
use serde_json::Value;
use std::{ffi::c_void, io::SeekFrom, sync::mpsc, time::Duration};
use tokio::{io::AsyncSeekExt, sync::mpsc as channel};

const UNAVAILABLE: &str = "phoneNoFrame";
const CHUNK: usize = 128 * 1024;
const BUDGET: usize = 16 * 1024 * 1024;

struct Request {
    offset: u64,
    count: usize,
    reply: mpsc::Sender<Vec<u8>>,
}

unsafe extern "C" {
    fn FileExpFirstFrame(
        length: i64,
        mov: bool,
        side: u32,
        read: unsafe extern "C" fn(*const c_void, u64, *mut u8, usize) -> bool,
        context: *const c_void,
    ) -> CFTypeRef;
}

unsafe extern "C" fn read_range(
    ctx: *const c_void,
    offset: u64,
    dst: *mut u8,
    count: usize,
) -> bool {
    // FileExpFirstFrame drains its serial queue before returning. The sender
    // stays alive on the blocking worker, and dst belongs to this callback.
    let tx = unsafe { &*ctx.cast::<channel::Sender<Request>>() };
    let (reply, response) = mpsc::channel();
    if tx
        .try_send(Request {
            offset,
            count,
            reply,
        })
        .is_err()
    {
        return false;
    }
    let Ok(data) = response.recv_timeout(Duration::from_secs(5)) else {
        return false;
    };
    if data.len() != count {
        return false;
    }
    unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), dst, count) };
    true
}

async fn frame(
    size: u64,
    mov: bool,
    side: u32,
    mut read: impl AsyncFnMut(u64, usize) -> Result<Vec<u8>>,
) -> Result<Value> {
    if size == 0 || size > i64::MAX as u64 {
        return Err(UNAVAILABLE.into());
    }
    let (tx, mut rx) = channel::channel::<Request>(1);
    let decoder = tokio::task::spawn_blocking(move || {
        let raw = unsafe {
            FileExpFirstFrame(
                size as i64,
                mov,
                side,
                read_range,
                std::ptr::from_ref(&tx).cast(),
            )
        };
        if raw.is_null() {
            return None;
        }
        let image = unsafe { CFType::wrap_under_create_rule(raw) };
        image_io::jpeg(&image).ok()
    });
    let mut budget = BUDGET;
    while let Some(Request {
        offset,
        count,
        reply,
    }) = rx.recv().await
    {
        if count == 0
            || count > CHUNK
            || count > budget
            || offset > size
            || count as u64 > size - offset
        {
            return Err(UNAVAILABLE.into());
        }
        budget -= count;
        let bytes = read(offset, count).await?;
        if bytes.len() != count || reply.send(bytes).is_err() {
            return Err(UNAVAILABLE.into());
        }
    }
    #[cfg(test)]
    eprintln!(
        "Video frame: {} bytes requested out of {size}",
        BUDGET - budget
    );
    decoder
        .await
        .ok()
        .flatten()
        .ok_or_else(|| UNAVAILABLE.into())
}

pub(super) async fn apple(
    afc: &mut AfcClient,
    path: String,
    mov: bool,
    side: u32,
) -> Result<Value> {
    let size = super::apple_size(afc, &path).await?;
    let mut file = afc
        .open(path, AfcFopenMode::RdOnly)
        .await
        .map_err(|_| READ)?;
    let mut position = 0;
    let result = frame(size, mov, side, async |offset, count| {
        if offset != position && file.seek(SeekFrom::Start(offset)).await? != offset {
            return Err(READ.into());
        }
        let bytes = file.read_n(count).await.map_err(|_| READ)?;
        position = offset + bytes.len() as u64;
        Ok(bytes)
    })
    .await;
    file.close().await.map_err(|_| READ)?;
    result
}

pub(super) async fn android(
    storage: &Storage,
    handle: ObjectHandle,
    size: u64,
    mov: bool,
    side: u32,
) -> Result<Value> {
    frame(size, mov, side, async |offset, count| {
        let range = ByteRange::Range {
            offset,
            len: count as u64,
        };
        let mut stream = storage
            .download(handle, range)
            .await
            .map_err(|_| UNAVAILABLE)?;
        let mut bytes = Vec::with_capacity(count);
        while let Some(chunk) = stream.next_chunk().await {
            let chunk = chunk.map_err(|_| READ)?;
            if chunk.len() > count - bytes.len() {
                return Err(READ.into());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::prelude::*;

    // Original 64x48 H.264 fixture, one red frame followed by two blue frames.
    const CLIP: &[u8] = include_bytes!("../../tests/fixtures/first-frame.mp4");

    fn assert_first_frame(value: &Value) {
        let encoded = value
            .as_str()
            .unwrap()
            .strip_prefix("data:image/jpeg;base64,")
            .unwrap();
        let image = image::load_from_memory(&BASE64_STANDARD.decode(encoded).unwrap())
            .unwrap()
            .to_rgb8();
        let [red, green, blue] = image.get_pixel(image.width() / 2, image.height() / 2).0;
        assert!(red > 200 && green < 40 && blue < 40);
    }

    #[test]
    fn seeks_to_end_and_reads_only_first_frame() {
        // Model a 64 MiB free atom between mdat and moov without allocating it.
        let gap = 64u32 * 1024 * 1024;
        let split = CLIP.windows(4).position(|k| k == b"moov").unwrap() - 4;
        let mut start = CLIP[..split].to_vec();
        start.extend(gap.to_be_bytes());
        start.extend(b"free");
        let size = CLIP.len() as u64 + u64::from(gap);
        let mut total = 0;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let value = rt
            .block_on(frame(size, false, 224, async |offset, count| {
                total += count;
                let bytes = (offset as usize..offset as usize + count)
                    .map(|pos| {
                        if pos >= split + gap as usize {
                            CLIP[pos - gap as usize]
                        } else {
                            start.get(pos).copied().unwrap_or(0)
                        }
                    })
                    .collect();
                Ok(bytes)
            }))
            .unwrap();
        assert_first_frame(&value);
        assert!(total <= BUDGET);
    }

    #[test]
    fn video_on_mtp_requires_range_reads() {
        use super::super::{Phone, run};
        use mtp_rs::virtual_device::{VirtualDeviceConfig, VirtualStorageConfig};
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("clip.MP4"), CLIP).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                for supported in [true, false] {
                    let phone = Phone::Android(
                        mtp_rs::mtp::MtpDevice::builder()
                            .open_virtual(VirtualDeviceConfig {
                                storages: vec![VirtualStorageConfig {
                                    description: "Internal".into(),
                                    capacity: 10000000,
                                    backing_dir: tmp.path().to_owned(),
                                    read_only: true,
                                }],
                                supports_partial_object: supported,
                                supports_partial_object_64: supported,
                                ..Default::default()
                            })
                            .await
                            .unwrap(),
                    );
                    let stores = phone.list(&[]).await.unwrap();
                    let id = stores[0]["key"].as_str().unwrap();
                    let rows = phone.list(&[id]).await.unwrap();
                    assert_eq!(rows[0]["videoFrame"], true);
                    let mut req = crate::actions::Request {
                        op: "phoneThumb".into(),
                        ..Default::default()
                    };
                    let result = run(&phone, &req, id, &[id, "clip.MP4"]).await;
                    if supported {
                        assert_first_frame(&result.unwrap());
                    } else {
                        assert_eq!(result.unwrap_err().to_string(), UNAVAILABLE);
                    }
                    req.op = "phoneOpen".into();
                    assert_eq!(
                        run(&phone, &req, id, &[id, "clip.MP4"])
                            .await
                            .unwrap_err()
                            .to_string(),
                        UNAVAILABLE
                    );
                }
            });
    }
}
