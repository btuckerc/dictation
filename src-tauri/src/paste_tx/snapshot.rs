//! Preserve native representations, including rich text, file URLs and images.
//! Avoid decoding a full bitmap on the main thread just to put it back.
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardContentsOptions, NSPasteboardItem, NSPasteboardWriting,
};
use objc2_foundation::NSArray;

pub(super) struct Snapshot(Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>>);

impl Snapshot {
    // Materialize every format before touching the clipboard. Abort if even
    // one representation is unavailable, rather than discard a file or image.
    pub(super) fn read(board: &NSPasteboard) -> Option<Self> {
        let mut objects = Vec::new();
        for source in board.pasteboardItems()?.iter() {
            let item = NSPasteboardItem::new();
            for kind in source.types().iter() {
                let data = source.dataForType(&kind)?;
                if !item.setData_forType(&data, &kind) {
                    return None;
                }
            }
            objects.push(ProtocolObject::from_retained(item));
        }
        Some(Self(objects))
    }

    pub(super) fn restore(&self, board: &NSPasteboard, expected: isize) -> bool {
        let objects = &self.0;
        if board.changeCount() != expected {
            return false;
        }
        // AppKit does not expose the source's sharing policy. Never widen
        // a device-only copy to Universal Clipboard during restoration.
        board.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
        objects.is_empty() || board.writeObjects(&NSArray::from_retained_slice(objects))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation::NSString;

    #[test]
    fn round_trip_and_respect_newer_copy() {
        objc2::rc::autoreleasepool(|_| {
            let board = NSPasteboard::pasteboardWithUniqueName();
            let text = NSString::from_str("public.utf8-plain-text");
            let html = NSString::from_str("public.html");
            board.clearContents();
            assert!(board.setString_forType(&NSString::from_str("original"), &text));
            assert!(board.setString_forType(&NSString::from_str("<b>original</b>"), &html));
            let snapshot = Snapshot::read(&board).unwrap();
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
