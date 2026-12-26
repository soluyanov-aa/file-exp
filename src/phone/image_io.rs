//! Downsample camera photos directly from USB memory, including EXIF orientation.
use crate::catalog::Result;
use base64::prelude::*;
use core_foundation::{
    base::{CFType, CFTypeRef, TCFType},
    boolean::CFBoolean,
    data::{CFData, CFDataCreateMutable, CFDataRef, CFMutableDataRef},
    dictionary::{CFDictionary, CFDictionaryRef},
    number::CFNumber,
    string::{CFString, CFStringRef},
};
use serde_json::{Value, json};
use std::{ptr::null, sync::Arc};

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    static kCGImageSourceCreateThumbnailFromImageAlways: CFStringRef;
    static kCGImageSourceCreateThumbnailWithTransform: CFStringRef;
    static kCGImageSourceThumbnailMaxPixelSize: CFStringRef;
    static kCGImageSourceShouldCache: CFStringRef;
    fn CGImageSourceCreateWithData(data: CFDataRef, options: CFDictionaryRef) -> CFTypeRef;
    fn CGImageSourceGetType(source: CFTypeRef) -> CFStringRef;
    fn CGImageSourceGetPrimaryImageIndex(source: CFTypeRef) -> usize;
    fn CGImageSourceCreateThumbnailAtIndex(
        source: CFTypeRef,
        index: usize,
        options: CFDictionaryRef,
    ) -> CFTypeRef;
    fn CGImageDestinationCreateWithData(
        data: CFMutableDataRef,
        kind: CFStringRef,
        count: usize,
        options: CFDictionaryRef,
    ) -> CFTypeRef;
    fn CGImageDestinationAddImage(dest: CFTypeRef, image: CFTypeRef, props: CFDictionaryRef);
    fn CGImageDestinationFinalize(dest: CFTypeRef) -> u8;
}

// All three ImageIO Create functions return retained CF objects or null.
unsafe fn created(raw: CFTypeRef) -> Result<CFType> {
    if raw.is_null() {
        return Err("phoneNoPreview".into());
    }
    Ok(unsafe { CFType::wrap_under_create_rule(raw) })
}

pub(super) fn thumbnail(bytes: Vec<u8>, side: u32, embedded: bool) -> Result<Value> {
    let input = CFData::from_arc(Arc::new(bytes));
    // The source references input until we finish rendering. The destination
    // writes to a new mutable buffer that we only read after finalization.
    unsafe {
        let source = created(CGImageSourceCreateWithData(
            input.as_concrete_TypeRef(),
            null(),
        ))?;
        let src = source.as_CFTypeRef();
        let kind = CGImageSourceGetType(src);
        if kind.is_null()
            || !matches!(
                CFString::wrap_under_get_rule(kind).to_string().as_str(),
                "public.jpeg" | "public.heic" | "public.heif" | "public.heics"
            )
        {
            return Err("phoneNoPreview".into());
        }
        let options = CFDictionary::from_CFType_pairs(&[
            (
                CFString::wrap_under_get_rule(kCGImageSourceShouldCache),
                CFBoolean::false_value().as_CFType(),
            ),
            (
                CFString::wrap_under_get_rule(kCGImageSourceCreateThumbnailFromImageAlways),
                CFBoolean::from(!embedded).as_CFType(),
            ),
            (
                CFString::wrap_under_get_rule(kCGImageSourceCreateThumbnailWithTransform),
                CFBoolean::true_value().as_CFType(),
            ),
            (
                CFString::wrap_under_get_rule(kCGImageSourceThumbnailMaxPixelSize),
                CFNumber::from(side as i32).as_CFType(),
            ),
        ]);
        let image = created(CGImageSourceCreateThumbnailAtIndex(
            src,
            CGImageSourceGetPrimaryImageIndex(src),
            options.as_concrete_TypeRef(),
        ))?;
        jpeg(&image)
    }
}

pub(super) fn jpeg(image: &CFType) -> Result<Value> {
    let jpeg = CFString::new("public.jpeg");
    unsafe {
        let raw = CFDataCreateMutable(null(), 0);
        if raw.is_null() {
            return Err("phoneNoPreview".into());
        }
        let output = CFData::wrap_under_create_rule(raw);
        let dest = created(CGImageDestinationCreateWithData(
            raw,
            jpeg.as_concrete_TypeRef(),
            1,
            null(),
        ))?;
        CGImageDestinationAddImage(dest.as_CFTypeRef(), image.as_CFTypeRef(), null());
        if CGImageDestinationFinalize(dest.as_CFTypeRef()) == 0 {
            return Err("phoneNoPreview".into());
        }
        Ok(json!(format!(
            "data:image/jpeg;base64,{}",
            BASE64_STANDARD.encode(output.bytes())
        )))
    }
}
