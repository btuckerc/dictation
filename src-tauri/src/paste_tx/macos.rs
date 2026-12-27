use super::snapshot::Snapshot;
use core_foundation::{
    base::{CFType, CFTypeRef, TCFType},
    string::{CFString, CFStringRef},
};
use objc2_app_kit::{NSPasteboard, NSPasteboardContentsOptions, NSPasteboardItem, NSWorkspace};
use objc2_foundation::{NSArray, NSString};
use std::{path::Path, thread, time::Duration};

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXUIElementCreateSystemWide() -> CFTypeRef;
    fn AXUIElementGetTypeID() -> usize;
    fn AXUIElementGetPid(element: CFTypeRef, pid: *mut i32) -> i32;
    fn AXUIElementCopyAttributeValue(
        element: CFTypeRef,
        attribute: CFStringRef,
        value: *mut CFTypeRef,
    ) -> i32;
    fn AXUIElementSetAttributeValue(
        element: CFTypeRef,
        attribute: CFStringRef,
        value: CFTypeRef,
    ) -> i32;
}

fn focused() -> Result<CFType, String> {
    // SAFETY: Adopt Create and Copy results exactly once. Keep the system
    // element and attribute alive until the call returns and validate the type.
    unsafe {
        let system = AXUIElementCreateSystemWide();
        if system.is_null() {
            return Err("Accessibility is unavailable".into());
        }
        let system = CFType::wrap_under_create_rule(system);
        let mut target = std::ptr::null();
        let status = AXUIElementCopyAttributeValue(
            system.as_CFTypeRef(),
            CFString::new("AXFocusedUIElement").as_concrete_TypeRef(),
            &mut target,
        );
        if status != 0 || target.is_null() {
            return Err(format!("No focused accessibility element ({status})"));
        }
        let target = CFType::wrap_under_create_rule(target);
        if target.type_of() != AXUIElementGetTypeID() {
            return Err("Invalid focused accessibility element".into());
        }
        Ok(target)
    }
}

fn uses_paste_command(id: &str, bundle: Option<&Path>) -> bool {
    matches!(
        id,
        "dev.btuckerc.angl"
            | "com.t3tools.t3code"
            | "com.google.Chrome"
            | "org.chromium.Chromium"
            | "com.microsoft.edgemac"
            | "com.brave.Browser"
            | "company.thebrowser.Browser"
    ) || bundle.is_some_and(|path| {
        path.join("Contents/Frameworks/Electron Framework.framework")
            .is_dir()
    })
}

/// Some web editors report success for AXSelectedText without updating the
/// editor's document. Choose one channel up front. A retry could double paste.
pub(crate) fn insert(
    text: &str,
    before: Duration,
    after: Duration,
    keep: bool,
    copy: impl FnOnce() -> Result<(), String>,
    send: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let target = focused()?;
    let app = NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .ok_or("No foreground application")?;
    let id = app
        .bundleIdentifier()
        .map(|s| s.to_string())
        .unwrap_or_default();
    let bundle = app
        .bundleURL()
        .and_then(|url| url.path())
        .map(|p| p.to_string());
    if uses_paste_command(&id, bundle.as_deref().map(Path::new)) {
        let mut pid = 0;
        // SAFETY: focused() checked the type and the retained element is still alive.
        if unsafe { AXUIElementGetPid(target.as_CFTypeRef(), &mut pid) } != 0
            || pid != app.processIdentifier()
            || crate::secure_input::is_enabled_now()
        {
            return Err("No safe foreground paste target".into());
        }
        log::debug!("Reliable paste using editor paste command");
        return paste_command(
            &NSPasteboard::generalPasteboard(),
            text,
            before,
            after,
            keep,
            || {
                if crate::secure_input::is_enabled_now() || focused()? != target {
                    return Err("Focus changed before paste".into());
                }
                Ok(())
            },
            send,
        );
    }
    // SAFETY: Hold the same focused element through the single selection edit.
    let status = unsafe {
        AXUIElementSetAttributeValue(
            target.as_CFTypeRef(),
            CFString::new("AXSelectedText").as_concrete_TypeRef(),
            CFString::new(text).as_CFTypeRef(),
        )
    };
    if status != 0 {
        return Err(format!(
            "Focused app could not confirm text insertion ({status})"
        ));
    }
    if keep {
        copy()?;
    }
    Ok(())
}

fn paste_command(
    board: &NSPasteboard,
    text: &str,
    before: Duration,
    after: Duration,
    keep: bool,
    validate: impl FnOnce() -> Result<(), String>,
    send: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let original = board.changeCount();
    let saved = Snapshot::read(board).ok_or("Unable to preserve clipboard contents")?;
    let item = NSPasteboardItem::new();
    if !item.setString_forType(
        &NSString::from_str(text),
        &NSString::from_str("public.utf8-plain-text"),
    ) {
        return Err("Unable to prepare transcript".into());
    }
    if !keep {
        for kind in [
            "org.nspasteboard.ConcealedType",
            "org.nspasteboard.TransientType",
        ] {
            if !item.setString_forType(&NSString::from_str(""), &NSString::from_str(kind)) {
                return Err("Unable to mark temporary paste".into());
            }
        }
    }
    if board.changeCount() != original {
        return Err("Clipboard changed while preparing paste".into());
    }
    let options = if keep {
        NSPasteboardContentsOptions::empty()
    } else {
        NSPasteboardContentsOptions::CurrentHostOnly
    };
    let owner = board.prepareForNewContentsWithOptions(options);
    let objects = [objc2::runtime::ProtocolObject::from_retained(item)];
    if !board.writeObjects(&NSArray::from_retained_slice(&objects)) {
        saved.restore(board, owner);
        return Err("Unable to publish transcript".into());
    }
    let published = board.changeCount();
    thread::sleep(before);
    let result = validate().and_then(|()| {
        if board.changeCount() != published {
            return Err("Clipboard changed before paste".into());
        }
        send()
    });
    if result.is_ok() && !keep {
        thread::sleep(after);
    }
    if (!keep || result.is_err())
        && board.changeCount() == published
        && !saved.restore(board, published)
    {
        log::warn!("Unable to restore the original clipboard after paste");
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choose_a_single_editor_channel() {
        assert!(!uses_paste_command("com.apple.TextEdit", None));
        assert!(!uses_paste_command("com.apple.Notes", None));
        assert!(uses_paste_command("dev.btuckerc.angl", None));
        assert!(uses_paste_command("com.t3tools.t3code", None));
        assert!(uses_paste_command("com.google.Chrome", None));
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(
            root.path()
                .join("Contents/Frameworks/Electron Framework.framework"),
        )
        .unwrap();
        assert!(uses_paste_command("other.electron.app", Some(root.path())));
    }

    #[test]
    fn never_paste_an_intervening_copy() {
        objc2::rc::autoreleasepool(|_| {
            let board = NSPasteboard::pasteboardWithUniqueName();
            let kind = NSString::from_str("public.utf8-plain-text");
            board.clearContents();
            let result = paste_command(
                &board,
                "transcript",
                Duration::ZERO,
                Duration::ZERO,
                false,
                || {
                    board.clearContents();
                    assert!(board.setString_forType(&NSString::from_str("new"), &kind));
                    Ok(())
                },
                || panic!("paste redirected"),
            );
            assert!(result.is_err());
            assert_eq!(board.stringForType(&kind).unwrap().to_string(), "new");
        });
    }

    #[test]
    fn clipboard_transaction_preserves_empty_original_and_newer_copies() {
        objc2::rc::autoreleasepool(|_| {
            let board = NSPasteboard::pasteboardWithUniqueName();
            let kind = NSString::from_str("public.utf8-plain-text");
            let paste = |keep, send: &mut dyn FnMut() -> Result<(), String>| {
                paste_command(
                    &board,
                    "first\n第二行",
                    Duration::ZERO,
                    Duration::ZERO,
                    keep,
                    || Ok(()),
                    send,
                )
            };
            board.clearContents();
            let mut calls = 0;
            paste(false, &mut || {
                calls += 1;
                assert_eq!(
                    board.stringForType(&kind).unwrap().to_string(),
                    "first\n第二行"
                );
                Ok(())
            })
            .unwrap();
            assert_eq!(calls, 1);
            assert!(board.stringForType(&kind).is_none());
            assert!(board.setString_forType(&NSString::from_str("old"), &kind));
            assert!(paste(false, &mut || Err("focus changed".into())).is_err());
            assert_eq!(board.stringForType(&kind).unwrap().to_string(), "old");
            paste(false, &mut || {
                board.clearContents();
                assert!(board.setString_forType(&NSString::from_str("newer"), &kind));
                Ok(())
            })
            .unwrap();
            assert_eq!(board.stringForType(&kind).unwrap().to_string(), "newer");
            paste(true, &mut || Ok(())).unwrap();
            assert_eq!(
                board.stringForType(&kind).unwrap().to_string(),
                "first\n第二行"
            );
        });
    }
}
