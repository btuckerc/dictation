// Included only in the input source. The test executable never queries system focus.
#import <Carbon/Carbon.h>

static __weak IMKInputController *active;
static uint64_t generation;

@interface DictationController : IMKInputController
@end
@implementation DictationController
- (void)activateServer:(id)sender {
    [super activateServer:sender];
    active = self;
    generation++;
}
- (void)deactivateServer:(id)sender {
    generation++;
    if (active == self) active = nil;
    [super deactivateServer:sender];
}
// Leave layout and ordinary input entirely to the host.
- (NSUInteger)recognizedEvents:(id)sender { return 0; }
- (BOOL)handleEvent:(NSEvent *)event client:(id)sender { return NO; }
@end

static id attribute(id element, CFStringRef name) {
    CFTypeRef result = NULL;
    if (element && AXUIElementCopyAttributeValue((__bridge AXUIElementRef)element,
                                                name, &result) == kAXErrorSuccess)
        return CFBridgingRelease(result);
    return nil;
}

static void invalidate(AXObserverRef observer, AXUIElementRef element,
                       CFStringRef name, void *context) {
    generation++;
}

@implementation Focus {
    uint64_t _generation;
    id _application, _field, _activation;
    pid_t _pid;
    AXObserverRef _observer;
    NSString *_identifier;
}
- (void)dealloc {
    if (_activation)
        [NSWorkspace.sharedWorkspace.notificationCenter removeObserver:_activation];
    if (_observer) {
        CFRunLoopRemoveSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(_observer),
                              kCFRunLoopCommonModes);
        CFRelease(_observer);
    }
}
- (BOOL)observe:(id)element name:(CFStringRef)name {
    return AXObserverAddNotification(_observer, (__bridge AXUIElementRef)element,
                                     name, NULL) == kAXErrorSuccess;
}
- (BOOL)capture {
    if (!active || IsSecureEventInputEnabled() || !AXIsProcessTrusted()) return NO;
    _generation = generation;
    _client = active.client;
    _identifier = [_client.uniqueClientIdentifierString copy];
    NSRunningApplication *app = NSWorkspace.sharedWorkspace.frontmostApplication;
    _pid = app.processIdentifier;
    if (!_identifier.length || _pid <= 0 || ![app.bundleIdentifier isEqual:_client.bundleIdentifier] ||
        [NSRunningApplication runningApplicationsWithBundleIdentifier:app.bundleIdentifier].count != 1)
        return NO;
    _application = CFBridgingRelease(AXUIElementCreateApplication(_pid));
    if (!_application || AXObserverCreate(_pid, invalidate, &_observer) != kAXErrorSuccess)
        return NO;
    CFRunLoopAddSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(_observer),
                       kCFRunLoopCommonModes);
    _activation = [NSWorkspace.sharedWorkspace.notificationCenter
        addObserverForName:NSWorkspaceDidActivateApplicationNotification object:nil
        queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) { generation++; }];
    if (![self observe:_application name:kAXFocusedUIElementChangedNotification] ||
        ![self observe:_application name:kAXFocusedWindowChangedNotification]) return NO;
    _field = attribute(_application, kAXFocusedUIElementAttribute);
    if (!_field || CFGetTypeID((__bridge CFTypeRef)_field) != AXUIElementGetTypeID() ||
        ![self observe:_field name:kAXSelectedTextChangedNotification] ||
        ![self observe:_field name:kAXValueChangedNotification]) return NO;
    return YES;
}
- (BOOL)held {
    return (NSEvent.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagControl |
            NSEventModifierFlagOption | NSEventModifierFlagShift | NSEventModifierFlagFunction)) != 0;
}
- (BOOL)current {
    id role = attribute(_field, kAXRoleAttribute);
    id subtype = attribute(_field, kAXSubroleAttribute);
    // Only ordinary text controls. Missing subrole is allowed for AXTextArea only.
    BOOL ordinary = ([role isEqual:(__bridge NSString *)kAXTextAreaRole] && !subtype) ||
        (([role isEqual:(__bridge NSString *)kAXTextFieldRole] ||
          [role isEqual:(__bridge NSString *)kAXTextAreaRole]) && [subtype isEqual:@"AXUnknown"]);
    id value = attribute(_field, kAXSelectedTextRangeAttribute);
    CFRange range;
    return ordinary && value && CFGetTypeID((__bridge CFTypeRef)value) == AXValueGetTypeID() &&
        AXValueGetValue((__bridge AXValueRef)value, kAXValueCFRangeType, &range) &&
        range.location >= 0 && range.length >= 0 &&
        (NSUInteger)range.location == _selection.location && (NSUInteger)range.length == _selection.length &&
        [attribute(_field, kAXFocusedAttribute) isEqual:@YES] &&
        [_field isEqual:attribute(_application, kAXFocusedUIElementAttribute)] &&
        [_identifier isEqual:_client.uniqueClientIdentifierString];
}
- (BOOL)activeSession {
    return active.client == _client && NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier == _pid &&
        !IsSecureEventInputEnabled() && generation == _generation;
}
@end
