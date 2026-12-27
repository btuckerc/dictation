// Offscreen AppKit editor, no window, system events, AX or IMK registration.
@interface Editor : NSTextView
@property(copy) NSString *scenario;
@end
@implementation Editor
- (BOOL)supportsUnicode { return ![_scenario isEqual:@"legacy"]; }
- (NSRange)markedRange {
    if ([_scenario isEqual:@"empty_mark"]) return NSMakeRange(0, 0);
    return [_scenario isEqual:@"marked"] ? NSMakeRange(1, 2) : NSMakeRange(NSNotFound, 0);
}
- (void)insertText:(id)text replacementRange:(NSRange)range {
    NSCAssert(range.location == NSNotFound && range.length == 0, @"selection");
    [super insertText:text replacementRange:range];
    NSString *expected = [NSString stringWithFormat:@"a%@z", text];
    NSCAssert([self.string isEqualToString:expected], @"editor mismatch");
    if (![_scenario isEqual:@"bench"]) {
        NSCAssert([self.string writeToFile:@"edit" atomically:YES encoding:NSUTF8StringEncoding
                                     error:NULL], @"fixture output");
    }
    if ([_scenario isEqual:@"ambiguous"]) [NSException raise:@"afterEdit" format:@"fixture"];
}
@end

@implementation Focus {
    NSString *_scenario;
    int _checks, _polls;
}
- (BOOL)capture {
    _scenario = [NSString stringWithContentsOfFile:@"scenario" encoding:NSUTF8StringEncoding error:NULL];
    Editor *editor = [[Editor alloc] initWithFrame:NSMakeRect(0, 0, 640, 100)];
    editor.string = @"a🐑z";
    editor.selectedRange = NSMakeRange(1, 2);
    editor.scenario = _scenario;
    _client = (id)editor;
    return ![_scenario isEqual:@"secure"];
}
- (BOOL)activeSession { return YES; }
- (BOOL)current {
    if (++_checks == 1) return YES;
    if (_checks == 3 && [_scenario isEqual:@"late_focus"]) return NO;
    if ([_scenario isEqual:@"stall"]) usleep(320000);
    return ![_scenario isEqual:@"focus"];
}
- (BOOL)held {
    if ([_scenario isEqual:@"late_mark"]) [(Editor *)_client setScenario:@"marked"];
    if ([_scenario isEqual:@"selection"]) [(Editor *)_client setSelectedRange:NSMakeRange(0, 0)];
    return [_scenario isEqual:@"held"] || ([_scenario isEqual:@"release"] && ++_polls < 3);
}
@end
