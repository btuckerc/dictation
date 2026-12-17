/// Replace the selection in one operation. Retain the focused element so a
/// focus change cannot redirect a later portion of a long transcript.
pub(crate) fn insert_selection(text: &str) -> Result<(), String> {
    use core_foundation::{
        base::{CFType, CFTypeRef, TCFType},
        string::{CFString, CFStringRef},
    };

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXUIElementCreateSystemWide() -> CFTypeRef;
        fn AXUIElementGetTypeID() -> usize;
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

    // SAFETY: The Create and Copy calls return retained CF objects, which we
    // adopt once after checking for null. All borrowed strings and elements
    // stay alive through the synchronous call. Check the returned type before
    // using it as an AXUIElement.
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
        let status = AXUIElementSetAttributeValue(
            target.as_CFTypeRef(),
            CFString::new("AXSelectedText").as_concrete_TypeRef(),
            CFString::new(text).as_CFTypeRef(),
        );
        // Even a timeout can mean the target inserted the text. Never retry
        // through another channel or send a separate Return key.
        if status != 0 {
            return Err(format!(
                "Focused app could not confirm text insertion ({status})"
            ));
        }
    }
    Ok(())
}
