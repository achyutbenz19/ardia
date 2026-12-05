use std::ffi::CStr;
use std::path::PathBuf;
use std::ptr;

use objc2::{AnyThread, Message, class, msg_send, rc::Retained, runtime::AnyObject};
#[expect(
    deprecated,
    reason = "Preserve the existing file-copy pasteboard format"
)]
use objc2_app_kit::NSFilenamesPboardType;
use objc2_app_kit::{
    NSPasteboard, NSPasteboardNameFind, NSPasteboardTypeFileURL, NSPasteboardTypeHTML,
    NSPasteboardTypePNG, NSPasteboardTypeRTF, NSPasteboardTypeRTFD, NSPasteboardTypeString,
    NSPasteboardTypeTIFF,
};
use objc2_foundation::{NSArray, NSAttributedString, NSData, NSString, NSURL};
use smallvec::SmallVec;
use strum::IntoEnumIterator as _;
#[cfg(test)]
use uuid::Uuid;

use gpui::{
    ClipboardEntry, ClipboardItem, ClipboardString, ExternalPaths, Image, ImageFormat, hash,
};

pub struct Pasteboard {
    inner: Retained<NSPasteboard>,
    text_hash_type: Retained<NSString>,
    metadata_type: Retained<NSString>,
}

impl Pasteboard {
    pub fn general() -> Option<Self> {
        let pasteboard: Option<Retained<NSPasteboard>> =
            unsafe { msg_send![class!(NSPasteboard), generalPasteboard] };
        pasteboard.map(Self::new)
    }

    pub fn find() -> Option<Self> {
        let pasteboard: Option<Retained<NSPasteboard>> =
            unsafe { msg_send![class!(NSPasteboard), pasteboardWithName: NSPasteboardNameFind] };
        pasteboard.map(Self::new)
    }

    pub fn with_name(name: &str) -> Self {
        Self::new(NSPasteboard::pasteboardWithName(&NSString::from_str(name)))
    }

    #[cfg(test)]
    pub fn unique() -> Self {
        let name = NSString::from_str(&format!("zed-test-pasteboard-{}", Uuid::new_v4()));
        Self::new(NSPasteboard::pasteboardWithName(&name))
    }

    fn new(inner: Retained<NSPasteboard>) -> Self {
        // These constructors return autoreleased objects, but a Pasteboard can
        // outlive the autorelease pool in which it was created.
        Self {
            inner,
            text_hash_type: NSString::from_str("zed-text-hash"),
            metadata_type: NSString::from_str("zed-metadata"),
        }
    }

    pub fn read(&self) -> Option<ClipboardItem> {
        unsafe {
            let first_item_file_url = self
                .first_item_file_url()
                .map(|url| NSURL::URLWithString(&url).filter(|url| url.isFileURL()));

            // Check for file paths first
            #[expect(
                deprecated,
                reason = "Preserve the existing file-copy pasteboard format"
            )]
            let filenames = match first_item_file_url {
                Some(None) => None,
                _ => self.inner.propertyListForType(NSFilenamesPboardType),
            };
            if let Some(filenames) = filenames
                .as_ref()
                .and_then(|filenames| filenames.downcast_ref::<NSArray>())
            {
                let mut paths = SmallVec::new();
                for file in filenames {
                    if let Some(file) = file.downcast_ref::<NSString>() {
                        let path = file.UTF8String();
                        if path.is_null() {
                            continue;
                        }
                        let path = CStr::from_ptr(path).to_string_lossy().into_owned();
                        paths.push(PathBuf::from(path));
                    }
                }
                if !paths.is_empty() {
                    let mut entries = vec![ClipboardEntry::ExternalPaths(ExternalPaths(paths))];

                    // Also include the string representation so text editors can
                    // paste the path as text.
                    if let Some(string_item) = self.read_string_from_pasteboard().or_else(|| {
                        let url = first_item_file_url.flatten()?.absoluteString()?;
                        Some(ClipboardEntry::String(ClipboardString::new(
                            url.to_string(),
                        )))
                    }) {
                        entries.push(string_item);
                    }

                    return Some(ClipboardItem { entries });
                }
            }

            // Next, check for a plain string.
            if let Some(string_entry) = self.read_string_from_pasteboard() {
                return Some(ClipboardItem {
                    entries: vec![string_entry],
                });
            }

            if let Some(string_entry) = self.read_plain_text_from_rich_text() {
                let mut entries = vec![string_entry];
                entries.extend(
                    ImageFormat::iter()
                        .find_map(|format| self.read_image(format))
                        .into_iter()
                        .flat_map(|item| item.entries),
                );
                return Some(ClipboardItem { entries });
            }

            // Finally, try the various supported image types.
            for format in ImageFormat::iter() {
                if let Some(item) = self.read_image(format) {
                    return Some(item);
                }
            }
        }

        None
    }

    fn read_image(&self, format: ImageFormat) -> Option<ClipboardItem> {
        let ut_type = UTType::from(format);

        let types = self.inner.types()?;
        if types.containsObject(ut_type.inner()) {
            self.data_for_type(ut_type.inner()).map(|bytes| {
                let id = hash(&bytes);

                ClipboardItem {
                    entries: vec![ClipboardEntry::Image(Image { format, bytes, id })],
                }
            })
        } else {
            None
        }
    }

    fn read_string_from_pasteboard(&self) -> Option<ClipboardEntry> {
        let pasteboard_types = self.inner.types()?;
        let string_type = NSString::from_str("public.utf8-plain-text");

        if !pasteboard_types.containsObject(&string_type) {
            return None;
        }

        let text_bytes = self.data_for_type(&string_type)?;

        let text = String::from_utf8_lossy(&text_bytes).to_string();
        let metadata = self
            .data_for_type(&self.text_hash_type)
            .and_then(|hash_bytes| {
                let hash_bytes = hash_bytes.as_slice().try_into().ok()?;
                let hash = u64::from_be_bytes(hash_bytes);
                let metadata = self.data_for_type(&self.metadata_type)?;

                if hash == ClipboardString::text_hash(&text) {
                    String::from_utf8(metadata).ok()
                } else {
                    None
                }
            });

        Some(ClipboardEntry::String(ClipboardString { text, metadata }))
    }

    /// The file URL flavor of the first pasteboard item, which AppKit also bridges to
    /// `NSFilenamesPboardType`, turning any non-file URL in it into the path `/`.
    fn first_item_file_url(&self) -> Option<Retained<NSString>> {
        unsafe {
            let items: Option<Retained<NSArray>> = msg_send![&*self.inner, pasteboardItems];
            let item: Option<Retained<AnyObject>> = msg_send![&*items?, firstObject];
            msg_send![&*item?, stringForType: NSPasteboardTypeFileURL]
        }
    }

    /// Converts RTFD, RTF or HTML on the pasteboard to plain text, in that order of preference,
    /// moving on to the next flavor whenever one holds no visible text.
    fn read_plain_text_from_rich_text(&self) -> Option<ClipboardEntry> {
        let types = self.inner.types()?;
        [RichText::Rtfd, RichText::Rtf, RichText::Html]
            .into_iter()
            .find_map(|kind| {
                let pasteboard_type = kind.pasteboard_type();
                if !types.containsObject(pasteboard_type) {
                    return None;
                }
                let data = self.inner.dataForType(pasteboard_type)?;
                let text: String = kind
                    .plain_text(&data)?
                    .chars()
                    .filter(|character| *character != ATTACHMENT_CHARACTER)
                    .collect();
                if text.trim().is_empty() {
                    return None;
                }
                Some(ClipboardEntry::String(ClipboardString::new(text)))
            })
    }

    fn data_for_type(&self, kind: &NSString) -> Option<Vec<u8>> {
        self.inner.dataForType(kind).map(|data| data.to_vec())
    }

    pub fn write(&self, item: ClipboardItem) {
        match item.entries.as_slice() {
            [] => {
                // Writing an empty list of entries just clears the clipboard.
                self.inner.clearContents();
            }
            [ClipboardEntry::String(string)] => {
                self.write_plaintext(string);
            }
            [ClipboardEntry::Image(image)] => {
                self.write_image(image);
            }
            [ClipboardEntry::ExternalPaths(_)] => {}
            _ => {
                // Agus NB: We're currently only writing string entries to the clipboard when we have more than one.
                //
                // This was the existing behavior before I refactored the outer clipboard code:
                // https://github.com/zed-industries/zed/blob/65f7412a0265552b06ce122655369d6cc7381dd6/crates/gpui/src/platform/mac/platform.rs#L1060-L1110
                //
                // Note how `any_images` is always `false`. We should fix that, but that's orthogonal to the refactor.

                let mut combined = ClipboardString {
                    text: String::new(),
                    metadata: None,
                };

                for entry in item.entries {
                    match entry {
                        ClipboardEntry::String(text) => {
                            combined.text.push_str(&text.text());
                            if combined.metadata.is_none() {
                                combined.metadata = text.metadata;
                            }
                        }
                        _ => {}
                    }
                }

                self.write_plaintext(&combined);
            }
        }
    }

    fn write_plaintext(&self, string: &ClipboardString) {
        unsafe {
            self.inner.clearContents();

            let text_bytes = NSData::with_bytes(string.text.as_bytes());
            self.inner
                .setData_forType(Some(&text_bytes), NSPasteboardTypeString);

            if let Some(metadata) = string.metadata.as_ref() {
                let hash_bytes = ClipboardString::text_hash(&string.text).to_be_bytes();
                let hash_bytes = NSData::with_bytes(&hash_bytes);
                self.inner
                    .setData_forType(Some(&hash_bytes), &self.text_hash_type);

                let metadata_bytes = NSData::with_bytes(metadata.as_bytes());
                self.inner
                    .setData_forType(Some(&metadata_bytes), &self.metadata_type);
            }
        }
    }

    fn write_image(&self, image: &Image) {
        self.inner.clearContents();

        let bytes = NSData::with_bytes(&image.bytes);

        self.inner
            .setData_forType(Some(&bytes), UTType::from(image.format).inner());
    }
}

const ATTACHMENT_CHARACTER: char = '\u{fffc}';

#[derive(Clone, Copy, PartialEq)]
enum RichText {
    Rtfd,
    Rtf,
    Html,
}

impl RichText {
    fn pasteboard_type(self) -> &'static NSString {
        unsafe {
            match self {
                Self::Rtfd => NSPasteboardTypeRTFD,
                Self::Rtf => NSPasteboardTypeRTF,
                Self::Html => NSPasteboardTypeHTML,
            }
        }
    }

    fn plain_text(self, data: &NSData) -> Option<String> {
        let no_attributes = ptr::null_mut::<*mut AnyObject>();
        let attributed: Option<Retained<NSAttributedString>> = unsafe {
            match self {
                Self::Rtfd => msg_send![
                    NSAttributedString::alloc(),
                    initWithRTFD: data,
                    documentAttributes: no_attributes
                ],
                Self::Rtf => msg_send![
                    NSAttributedString::alloc(),
                    initWithRTF: data,
                    documentAttributes: no_attributes
                ],
                Self::Html => return plain_text_of_html(data),
            }
        };
        Some(attributed?.string().to_string())
    }
}

const NS_XML_DOCUMENT_TIDY_HTML: usize = 1 << 9;
const NS_XML_NODE_LOAD_EXTERNAL_ENTITIES_NEVER: usize = 1 << 19;
const NS_UTF8_STRING_ENCODING: usize = 4;
const NS_WINDOWS_CP1252_STRING_ENCODING: usize = 12;

/// Extracts the visible text of HTML with Foundation's XML parser in tidy-HTML mode, without
/// WebKit: external entities are never loaded, nothing is fetched, and `head`, `script`, `style`,
/// `noscript` and `template` are dropped. Safe on any thread.
fn plain_text_of_html(data: &NSData) -> Option<String> {
    let html = decode_html(data);
    unsafe {
        let document: Option<Retained<AnyObject>> = msg_send![
            msg_send![class!(NSXMLDocument), alloc],
            initWithXMLString: &*html,
            options: NS_XML_DOCUMENT_TIDY_HTML | NS_XML_NODE_LOAD_EXTERNAL_ENTITIES_NEVER,
            error: ptr::null_mut::<*mut AnyObject>()
        ];
        let document = document?;
        let root: Option<Retained<AnyObject>> = msg_send![&*document, rootElement];
        let root = root?;
        let nodes_for_xpath = |xpath: &str| -> Vec<Retained<AnyObject>> {
            let nodes: Option<Retained<NSArray>> = msg_send![
                &*document,
                nodesForXPath: &*NSString::from_str(xpath),
                error: ptr::null_mut::<*mut AnyObject>()
            ];
            nodes.map(|nodes| nodes.to_vec()).unwrap_or_default()
        };
        for hidden in nodes_for_xpath("//head|//script|//style|//noscript|//template") {
            let _: () = msg_send![&*hidden, detach];
        }
        for block in nodes_for_xpath(
            "//br|//p|//div|//li|//tr|//td|//th|//h1|//h2|//h3|//h4|//h5|//h6|//pre|//blockquote",
        ) {
            let line_break: Retained<AnyObject> = msg_send![
                class!(NSXMLNode),
                textWithStringValue: &*NSString::from_str("\n")
            ];
            let _: () = msg_send![&*block, addChild: &*line_break];
        }
        let text: Option<Retained<NSString>> = msg_send![&*root, stringValue];
        Some(text?.to_string())
    }
}

fn decode_html(data: &NSData) -> Retained<NSString> {
    let bytes = data.to_vec();
    let decode = |encoding: usize| -> Option<Retained<NSString>> {
        unsafe { msg_send![NSString::alloc(), initWithData: data, encoding: encoding] }
    };
    declared_html_encoding(&bytes)
        .and_then(decode)
        .or_else(|| {
            std::str::from_utf8(&bytes)
                .is_ok()
                .then(|| decode(NS_UTF8_STRING_ENCODING))
                .flatten()
        })
        .or_else(|| decode(NS_WINDOWS_CP1252_STRING_ENCODING))
        .unwrap_or_default()
}

fn declared_html_encoding(bytes: &[u8]) -> Option<usize> {
    let head = bytes[..bytes.len().min(65536)].to_ascii_lowercase();
    let mut rest = head.as_slice();
    while let Some(start) = find(rest, b"<meta") {
        rest = &rest[start + b"<meta".len()..];
        let tag = &rest[..find(rest, b">").unwrap_or(rest.len())];
        let Some(charset) = find(tag, b"charset") else {
            continue;
        };
        let value = tag[charset + b"charset".len()..].trim_ascii_start();
        let Some(value) = value.strip_prefix(b"=") else {
            continue;
        };
        let value = value.trim_ascii_start();
        let value = value
            .strip_prefix(b"\"")
            .or_else(|| value.strip_prefix(b"'"))
            .unwrap_or(value)
            .trim_ascii_start();
        let name_len = value
            .iter()
            .take_while(|byte| byte.is_ascii_alphanumeric() || b"_.:-".contains(byte))
            .count();
        if name_len == 0 {
            continue;
        }
        let name = std::str::from_utf8(&value[..name_len]).ok()?;
        return iana_to_ns_string_encoding(name);
    }
    None
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn iana_to_ns_string_encoding(name: &str) -> Option<usize> {
    use core_foundation::{base::TCFType as _, string::CFString};
    use core_foundation_sys::string::{
        CFStringConvertEncodingToNSStringEncoding, CFStringConvertIANACharSetNameToEncoding,
        kCFStringEncodingInvalidId,
    };
    let name = CFString::new(name);
    let encoding = unsafe { CFStringConvertIANACharSetNameToEncoding(name.as_concrete_TypeRef()) };
    if encoding == kCFStringEncodingInvalidId {
        return None;
    }
    Some(unsafe { CFStringConvertEncodingToNSStringEncoding(encoding) } as usize)
}

impl From<ImageFormat> for UTType {
    fn from(value: ImageFormat) -> Self {
        match value {
            ImageFormat::Png => Self::png(),
            ImageFormat::Jpeg => Self::jpeg(),
            ImageFormat::Tiff => Self::tiff(),
            ImageFormat::Webp => Self::webp(),
            ImageFormat::Gif => Self::gif(),
            ImageFormat::Bmp => Self::bmp(),
            ImageFormat::Svg => Self::svg(),
            ImageFormat::Ico => Self::ico(),
            ImageFormat::Pnm => Self::pnm(),
        }
    }
}

// See https://developer.apple.com/documentation/uniformtypeidentifiers/uttype-swift.struct/
pub struct UTType(Retained<NSString>);

impl UTType {
    pub fn png() -> Self {
        // https://developer.apple.com/documentation/uniformtypeidentifiers/uttype-swift.struct/png
        Self(unsafe { NSPasteboardTypePNG }.retain()) // This is a rare case where there's a built-in NSPasteboardType
    }

    pub fn jpeg() -> Self {
        // https://developer.apple.com/documentation/uniformtypeidentifiers/uttype-swift.struct/jpeg
        Self(NSString::from_str("public.jpeg"))
    }

    pub fn gif() -> Self {
        // https://developer.apple.com/documentation/uniformtypeidentifiers/uttype-swift.struct/gif
        Self(NSString::from_str("com.compuserve.gif"))
    }

    pub fn webp() -> Self {
        // https://developer.apple.com/documentation/uniformtypeidentifiers/uttype-swift.struct/webp
        Self(NSString::from_str("org.webmproject.webp"))
    }

    pub fn bmp() -> Self {
        // https://developer.apple.com/documentation/uniformtypeidentifiers/uttype-swift.struct/bmp
        Self(NSString::from_str("com.microsoft.bmp"))
    }

    pub fn svg() -> Self {
        // https://developer.apple.com/documentation/uniformtypeidentifiers/uttype-swift.struct/svg
        Self(NSString::from_str("public.svg-image"))
    }

    pub fn ico() -> Self {
        // https://developer.apple.com/documentation/uniformtypeidentifiers/uttype-swift.struct/ico
        Self(NSString::from_str("com.microsoft.ico"))
    }

    pub fn tiff() -> Self {
        // https://developer.apple.com/documentation/uniformtypeidentifiers/uttype-swift.struct/tiff
        Self(unsafe { NSPasteboardTypeTIFF }.retain()) // This is a rare case where there's a built-in NSPasteboardType
    }

    pub fn pnm() -> Self {
        //https://en.wikipedia.org/w/index.php?title=Netpbm&oldid=1336679433 under Uniform Type Identifier
        Self(NSString::from_str("public.pbm"))
    }

    fn inner(&self) -> &NSString {
        &self.0
    }
}

