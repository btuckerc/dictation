//! Preserve native representations, including rich text, file URLs and images.
//! Avoid decoding a full bitmap on the main thread just to put it back.
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardContentsOptions, NSPasteboardItem, NSPasteboardWriting,
};
use objc2_foundation::{NSArray, NSData, NSString};

pub(super) struct Snapshot(Vec<Vec<(String, Vec<u8>)>>);

impl Snapshot {
    pub(super) fn read(board: &NSPasteboard) -> Self {
        let mut items = Vec::new();
        if let Some(contents) = board.pasteboardItems() {
            for item in contents.iter() {
                let mut formats = Vec::new();
                for kind in item.types().iter() {
                    if let Some(data) = item.dataForType(&kind) {
                        formats.push((kind.to_string(), data.to_vec()));
                    }
                }
                if !formats.is_empty() {
                    items.push(formats);
                }
            }
        }
        Self(items)
    }

    pub(super) fn restore(&self, board: &NSPasteboard, expected: isize) -> bool {
        let mut objects: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = Vec::new();
        for formats in &self.0 {
            let item = NSPasteboardItem::new();
            for (kind, data) in formats {
                if !item.setData_forType(&NSData::with_bytes(data), &NSString::from_str(kind)) {
                    return false;
                }
            }
            objects.push(ProtocolObject::from_retained(item));
        }
        if board.changeCount() != expected {
            return false;
        }
        // AppKit does not expose the source's sharing policy. Never widen
        // a device-only copy to Universal Clipboard during restoration.
        board.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
        objects.is_empty() || board.writeObjects(&NSArray::from_retained_slice(&objects))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_respect_newer_copy() {
        objc2::rc::autoreleasepool(|_| {
            let board = NSPasteboard::pasteboardWithUniqueName();
            let text = NSString::from_str("public.utf8-plain-text");
            let html = NSString::from_str("public.html");
            board.clearContents();
            assert!(board.setString_forType(&NSString::from_str("original"), &text));
            assert!(board.setString_forType(&NSString::from_str("<b>original</b>"), &html));
            let snapshot = Snapshot::read(&board);
            board.clearContents();
            board.setString_forType(&NSString::from_str("transcript"), &text);
            assert!(snapshot.restore(&board, board.changeCount()));
            assert_eq!(board.stringForType(&text).unwrap().to_string(), "original");
            assert_eq!(
                board.stringForType(&html).unwrap().to_string(),
                "<b>original</b>"
            );
            let old = board.changeCount();
            board.clearContents();
            board.setString_forType(&NSString::from_str("new copy"), &text);
            assert!(!snapshot.restore(&board, old));
            assert_eq!(board.stringForType(&text).unwrap().to_string(), "new copy");
        });
    }
}
